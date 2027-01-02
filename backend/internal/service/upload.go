package service

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"maps"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

var (
	ErrUploadConflict      = errors.New("upload session metadata conflict")
	ErrUploadNotFound      = errors.New("upload session not found")
	ErrUploadChunkRange    = errors.New("upload status start chunk out of range")
	ErrChunkSizeMismatch   = errors.New("chunk body size mismatch")
	ErrChecksumMismatch    = errors.New("checksum mismatch")
	ErrFinalChecksumNeeded = errors.New("final chunk checksum required")
)

type UploadChunk struct {
	UploadID    string
	ChunkIndex  int
	TotalChunks int
	ChunkSize   int64
	TotalSize   int64
	Checksum    string
	CreateOnly  bool
}

func (chunk UploadChunk) ExpectedSize() int64 {
	if chunk.ChunkIndex == chunk.TotalChunks-1 {
		return chunk.TotalSize - int64(chunk.ChunkIndex)*chunk.ChunkSize
	}
	return chunk.ChunkSize
}

type UploadResult struct {
	UploadID       string `json:"uploadId"`
	ChunkIndex     int    `json:"chunkIndex"`
	ReceivedChunks int    `json:"receivedChunks"`
	TotalChunks    int    `json:"totalChunks"`
	Complete       bool   `json:"complete"`
	Path           string `json:"path,omitempty"`
}

type UploadStatus struct {
	UploadID       string    `json:"uploadId"`
	Path           string    `json:"path"`
	TotalChunks    int       `json:"totalChunks"`
	ReceivedChunks int       `json:"receivedChunks"`
	MissingChunks  []int     `json:"missingChunks"`
	NextChunk      int       `json:"nextChunk,omitempty"`
	Complete       bool      `json:"complete"`
	CreatedAt      time.Time `json:"createdAt"`
	LastActivity   time.Time `json:"lastActivity"`
}

type UploadService interface {
	StartCleanup(context.Context)
	StopCleanup()
	// Sessions belong to the account that sent the first chunk. Another account
	// using the same upload ID gets its own session and never sees this one.
	AcceptChunk(ctx context.Context, owner, path string, chunk UploadChunk, body io.Reader) (*UploadResult, error)
	Status(owner, id string, startChunk int) (*UploadStatus, error)
	Discard(owner, id string)
}

type uploadKey struct {
	owner string
	id    string
}

type uploadSession struct {
	key            uploadKey
	id             string
	path           string
	totalChunks    int
	chunkSize      int64
	totalSize      int64
	receivedChunks map[int]bool
	expectedHash   string
	createOnly     bool
	tempDir        string
	createdAt      time.Time
	lastActivity   time.Time
	activeRequests int
	terminal       bool
	discarded      bool
	terminalPath   string
	terminalErr    error
	processMu      sync.Mutex
	mu             sync.RWMutex
}

type uploadService struct {
	files    FileStreamer
	tempRoot string
	sessions map[uploadKey]*uploadSession
	mu       sync.RWMutex
	cancel   context.CancelFunc
	wg       sync.WaitGroup
}

func NewUploadService(files FileStreamer, tempRoot string) UploadService {
	if tempRoot == "" {
		tempRoot = os.TempDir()
	}
	return &uploadService{
		files:    files,
		tempRoot: tempRoot,
		sessions: make(map[uploadKey]*uploadSession),
	}
}

func (s *uploadService) StartCleanup(parent context.Context) {
	s.mu.Lock()
	if s.cancel != nil {
		s.mu.Unlock()
		return
	}
	ctx, cancel := context.WithCancel(parent)
	s.cancel = cancel
	s.mu.Unlock()

	s.wg.Go(func() {
		ticker := time.NewTicker(config.SessionCleanupInterval)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-ticker.C:
				s.cleanupExpired()
			}
		}
	})
}

func (s *uploadService) StopCleanup() {
	s.mu.Lock()
	cancel := s.cancel
	s.cancel = nil
	s.mu.Unlock()
	if cancel != nil {
		cancel()
		s.wg.Wait()
	}
}

type contextWriteResolver interface {
	ResolveForWriteContext(ctx context.Context, path string) (*model.MountPoint, string, error)
}

func resolveForWriteWithCtx(ctx context.Context, files FileStreamer, path string) (*model.MountPoint, string, error) {
	if resolver, ok := files.(contextWriteResolver); ok {
		return resolver.ResolveForWriteContext(ctx, path)
	}
	return files.ResolveForWrite(path)
}

func (s *uploadService) AcceptChunk(
	ctx context.Context,
	owner string,
	path string,
	chunk UploadChunk,
	body io.Reader,
) (*UploadResult, error) {
	if chunk.ChunkSize < 1 || chunk.TotalSize < 0 || chunk.TotalChunks < 1 || chunk.ChunkIndex < 0 || chunk.ChunkIndex >= chunk.TotalChunks {
		return nil, ErrChunkSizeMismatch
	}
	expectedChunks := int64(1)
	if chunk.TotalSize > 0 {
		expectedChunks = 1 + (chunk.TotalSize-1)/chunk.ChunkSize
	}
	if int64(chunk.TotalChunks) != expectedChunks {
		return nil, ErrChunkSizeMismatch
	}
	_, destination, err := resolveForWriteWithCtx(ctx, s.files, path)
	if err != nil {
		return nil, err
	}
	session, err := s.getOrCreate(owner, path, chunk)
	if err != nil {
		return nil, err
	}
	defer s.releaseSession(session)
	session.processMu.Lock()
	defer session.processMu.Unlock()

	if result, err, terminal := session.terminalResult(chunk.ChunkIndex); terminal {
		return result, err
	}
	if chunk.ChunkIndex == chunk.TotalChunks-1 && chunk.Checksum == "" {
		return nil, ErrFinalChecksumNeeded
	}
	if chunk.ChunkIndex == chunk.TotalChunks-1 {
		if err := session.setExpectedHash(strings.TrimPrefix(chunk.Checksum, "sha256:")); err != nil {
			return nil, err
		}
	}
	if session.hasChunk(chunk.ChunkIndex) {
		return session.result(chunk.ChunkIndex, ""), nil
	}

	chunkPath := filepath.Join(session.tempDir, fmt.Sprintf("chunk_%d", chunk.ChunkIndex))
	chunkFile, err := os.OpenFile(chunkPath, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return nil, fmt.Errorf("create chunk: %w", err)
	}
	expectedSize := chunk.ExpectedSize()
	written, copyErr := io.Copy(chunkFile, io.LimitReader(body, expectedSize+1))
	closeErr := chunkFile.Close()
	if copyErr != nil || closeErr != nil {
		_ = os.Remove(chunkPath)
		return nil, fmt.Errorf("write chunk: %w", errors.Join(copyErr, closeErr))
	}
	if written != expectedSize {
		_ = os.Remove(chunkPath)
		return nil, ErrChunkSizeMismatch
	}
	if err := ctx.Err(); err != nil {
		_ = os.Remove(chunkPath)
		return nil, err
	}

	session.markChunk(chunk.ChunkIndex)
	if !session.complete() {
		return session.result(chunk.ChunkIndex, ""), nil
	}

	if err := s.assemble(ctx, session, destination, session.getExpectedHash()); err != nil {
		session.finish("", err)
		return nil, err
	}
	session.finish(path, nil)
	return session.result(chunk.ChunkIndex, path), nil
}

// Discard prevents future publication and removes temporary chunks after active readers exit.
func (s *uploadService) Discard(owner, id string) {
	key := uploadKey{owner: owner, id: id}
	s.mu.Lock()
	session := s.sessions[key]
	var temporary string
	if session != nil {
		session.mu.Lock()
		session.discarded = true
		if session.activeRequests == 0 {
			delete(s.sessions, key)
			temporary = session.tempDir
		}
		session.mu.Unlock()
	}
	s.mu.Unlock()
	if temporary != "" {
		_ = os.RemoveAll(temporary)
	}
}

func (s *uploadService) Status(owner, id string, startChunk int) (*UploadStatus, error) {
	s.mu.RLock()
	session := s.sessions[uploadKey{owner: owner, id: id}]
	s.mu.RUnlock()
	if session == nil {
		return nil, ErrUploadNotFound
	}
	return session.status(startChunk)
}

func (s *uploadService) getOrCreate(owner, path string, chunk UploadChunk) (*uploadSession, error) {
	key := uploadKey{owner: owner, id: chunk.UploadID}
	s.mu.Lock()
	defer s.mu.Unlock()
	if existing := s.sessions[key]; existing != nil {
		if existing.path != path || existing.totalChunks != chunk.TotalChunks ||
			existing.chunkSize != chunk.ChunkSize || existing.totalSize != chunk.TotalSize || existing.createOnly != chunk.CreateOnly {
			return nil, ErrUploadConflict
		}
		existing.acquire()
		return existing, nil
	}

	if err := os.MkdirAll(s.tempRoot, 0o700); err != nil {
		return nil, err
	}
	if err := os.Chmod(s.tempRoot, 0o700); err != nil {
		return nil, err
	}
	tempDir, err := os.MkdirTemp(s.tempRoot, "upload-*")
	if err != nil {
		return nil, err
	}
	now := time.Now()
	session := &uploadSession{
		key:            key,
		id:             chunk.UploadID,
		path:           path,
		totalChunks:    chunk.TotalChunks,
		chunkSize:      chunk.ChunkSize,
		totalSize:      chunk.TotalSize,
		createOnly:     chunk.CreateOnly,
		receivedChunks: make(map[int]bool),
		tempDir:        tempDir,
		createdAt:      now,
		lastActivity:   now,
		activeRequests: 1,
	}
	s.sessions[key] = session
	return session, nil
}

func (s *uploadService) assemble(
	ctx context.Context,
	session *uploadSession,
	destination string,
	expectedChecksum string,
) error {
	// Chunk receipt may span minutes; the original resolved parent can change.
	_, currentDestination, err := resolveForWriteWithCtx(ctx, s.files, session.path)
	if err != nil {
		return err
	}
	if currentDestination != destination {
		return ErrPermissionDenied
	}
	fsys := s.files.GetFilesystem()
	if err := fsys.MkdirAll(filepath.Dir(destination), 0o755); err != nil {
		return err
	}
	temporary := destination + ".uploading." + session.id
	destinationFile, err := fsys.OpenFile(temporary, os.O_CREATE|os.O_WRONLY|os.O_EXCL, 0o644)
	if err != nil {
		return err
	}
	complete := false
	fileClosed := false
	defer func() {
		if !fileClosed {
			_ = destinationFile.Close()
		}
		if !complete {
			_ = fsys.Remove(temporary)
		}
	}()

	hasher := sha256.New()
	writer := io.MultiWriter(destinationFile, hasher)
	buffer := make([]byte, config.FileCopyBufferSize)
	for index := 0; index < session.totalChunks; index++ {
		if err := ctx.Err(); err != nil {
			return err
		}
		chunkFile, err := os.Open(filepath.Join(session.tempDir, fmt.Sprintf("chunk_%d", index)))
		if err != nil {
			return err
		}
		_, copyErr := io.CopyBuffer(writer, chunkFile, buffer)
		closeErr := chunkFile.Close()
		if copyErr != nil || closeErr != nil {
			return errors.Join(copyErr, closeErr)
		}
	}

	actualChecksum := hex.EncodeToString(hasher.Sum(nil))
	if actualChecksum != expectedChecksum {
		return fmt.Errorf("%w: expected %s, got %s", ErrChecksumMismatch, expectedChecksum, actualChecksum)
	}
	closeErr := destinationFile.Close()
	fileClosed = true
	if closeErr != nil {
		return closeErr
	}
	// Revalidate confinement at publication after assembling potentially many chunks.
	_, confined, err := resolveForWriteWithCtx(ctx, s.files, session.path)
	if err != nil {
		return err
	}
	if confined != destination {
		return ErrPermissionDenied
	}
	if err := ctx.Err(); err != nil {
		return err
	}
	publish := fsys.Rename
	if session.createOnly {
		publish = fsys.RenameNoReplace
	}
	session.mu.Lock()
	defer session.mu.Unlock()
	if session.discarded {
		return context.Canceled
	}
	if err := publish(temporary, destination); err != nil {
		if errors.Is(err, os.ErrExist) {
			return ErrPathExists
		}
		return err
	}
	complete = true
	if notifier, ok := s.files.(changeNotifier); ok {
		notifier.notifyChanged(session.path)
	}
	return nil
}

func (s *uploadService) cleanupExpired() {
	s.mu.Lock()
	defer s.mu.Unlock()
	now := time.Now()
	maps.DeleteFunc(s.sessions, func(_ uploadKey, session *uploadSession) bool {
		session.mu.RLock()
		expired := session.activeRequests == 0 &&
			now.Sub(session.lastActivity) > config.SessionTimeout
		session.mu.RUnlock()
		if expired {
			_ = os.RemoveAll(session.tempDir)
			return true
		}
		return false
	})
}

func (s *uploadService) releaseSession(session *uploadSession) {
	var tempDir string
	s.mu.Lock()
	session.mu.Lock()
	session.activeRequests--
	session.lastActivity = time.Now()
	if (session.terminal || session.discarded) && session.activeRequests == 0 && s.sessions[session.key] == session {
		tempDir = session.tempDir
		delete(s.sessions, session.key)
	}
	session.mu.Unlock()
	s.mu.Unlock()
	if tempDir != "" {
		_ = os.RemoveAll(tempDir)
	}
}

func (s *uploadSession) acquire() {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.activeRequests++
	s.lastActivity = time.Now()
}

func (s *uploadSession) finish(path string, err error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.terminal = true
	s.terminalPath = path
	s.terminalErr = err
}

func (s *uploadSession) terminalResult(chunkIndex int) (*UploadResult, error, bool) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	if s.discarded {
		return nil, context.Canceled, true
	}
	if !s.terminal {
		return nil, nil, false
	}
	if s.terminalErr != nil {
		return nil, s.terminalErr, true
	}
	return &UploadResult{
		UploadID:       s.id,
		ChunkIndex:     chunkIndex,
		ReceivedChunks: len(s.receivedChunks),
		TotalChunks:    s.totalChunks,
		Complete:       true,
		Path:           s.terminalPath,
	}, nil, true
}

func (s *uploadSession) hasChunk(index int) bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.receivedChunks[index]
}

func (s *uploadSession) setExpectedHash(hash string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.expectedHash != "" && s.expectedHash != hash {
		return ErrUploadConflict
	}
	s.expectedHash = hash
	s.lastActivity = time.Now()
	return nil
}

func (s *uploadSession) getExpectedHash() string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.expectedHash
}

func (s *uploadSession) markChunk(index int) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.receivedChunks[index] = true
	s.lastActivity = time.Now()
}

func (s *uploadSession) complete() bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return len(s.receivedChunks) == s.totalChunks
}

func (s *uploadSession) result(chunkIndex int, path string) *UploadResult {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return &UploadResult{
		UploadID:       s.id,
		ChunkIndex:     chunkIndex,
		ReceivedChunks: len(s.receivedChunks),
		TotalChunks:    s.totalChunks,
		Complete:       len(s.receivedChunks) == s.totalChunks,
		Path:           path,
	}
}

func (s *uploadSession) status(start int) (*UploadStatus, error) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	if start < 0 || start >= s.totalChunks {
		return nil, ErrUploadChunkRange
	}
	// Bound the scan even if every index in this page has already arrived.
	count := min(config.UploadStatusPageSize, s.totalChunks-start)
	end := start + count
	missing := make([]int, 0, min(count, s.totalChunks-len(s.receivedChunks)))
	for index := start; index < end; index++ {
		if !s.receivedChunks[index] {
			missing = append(missing, index)
		}
	}
	status := &UploadStatus{
		UploadID:       s.id,
		Path:           s.path,
		TotalChunks:    s.totalChunks,
		ReceivedChunks: len(s.receivedChunks),
		MissingChunks:  missing,
		Complete:       len(s.receivedChunks) == s.totalChunks,
		CreatedAt:      s.createdAt,
		LastActivity:   s.lastActivity,
	}
	if end < s.totalChunks {
		status.NextChunk = end
	}
	return status, nil
}

// CreateUploadDirectory atomically claims a new directory for a copy operation.
func CreateUploadDirectory(files FileStreamer, path string) error {
	_, destination, err := files.ResolveForWrite(path)
	if err != nil {
		return err
	}
	if err := files.GetFilesystem().Mkdir(destination, 0755); err != nil {
		if errors.Is(err, os.ErrExist) {
			return ErrPathExists
		}
		return err
	}
	return nil
}
