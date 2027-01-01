package service

import (
	"context"
	"encoding/hex"
	"encoding/json"
	"errors"
	"io/fs"
	"os"
	pathpkg "path"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"syscall"
	"time"

	"github.com/rs/zerolog/log"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

// ErrInvalidRecentFiles is a record request without paths, or with more than the list keeps.
var ErrInvalidRecentFiles = errors.New("invalid recent files request")

// errNotRecordable marks a folder, a special file or a file the account cannot read, which Recent skips.
var errNotRecordable = errors.New("not a readable regular file")

// recentRecord is one stored use. Records are kept newest first.
type recentRecord struct {
	Path   string    `json:"path"`
	UsedAt time.Time `json:"usedAt"`
	// Device is the device of the file's folder when it was used; 0 is unknown,
	// and an unknown device never lets a missing file count as deleted.
	Device uint64 `json:"device,omitempty"`
}

// RecentStore keeps each account's recently used files as virtual paths in
// the data directory. It never touches user files; RecentFiles reads them.
type RecentStore struct {
	fs  filesystem.FS
	dir string
	now func() time.Time
	mu  sync.Mutex
}

func NewRecentStore(fsys filesystem.FS, dataDir string) *RecentStore {
	if dataDir == "" {
		dataDir = config.DefaultDataDir
	}
	return &RecentStore{fs: fsys, dir: filepath.Join(dataDir, config.RecentDirName), now: time.Now}
}

// add puts uses first in order, so the last one is the newest, and drops older uses of their paths.
func (s *RecentStore) add(username string, uses []recentRecord) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	records, err := s.readLocked(username)
	if err != nil {
		return err
	}
	now := s.now().UTC()
	for _, use := range uses {
		records = slices.DeleteFunc(records, func(record recentRecord) bool { return record.Path == use.Path })
		use.UsedAt = now
		records = slices.Insert(records, 0, use)
	}
	return s.writeLocked(username, records[:min(len(records), config.RecentFilesLimit)])
}

func (s *RecentStore) list(username string) ([]recentRecord, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.readLocked(username)
}

// forget drops records found gone. A path used again since it was read is kept.
func (s *RecentStore) forget(username string, gone []recentRecord) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	records, err := s.readLocked(username)
	if err != nil {
		return err
	}
	kept := slices.DeleteFunc(records, func(record recentRecord) bool {
		return slices.ContainsFunc(gone, func(old recentRecord) bool {
			return old.Path == record.Path && old.UsedAt.Equal(record.UsedAt)
		})
	})
	return s.writeLocked(username, kept)
}

// Clear forgets every recent file of the account.
func (s *RecentStore) Clear(username string) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.writeLocked(username, nil)
}

// Prune deletes the lists, including interrupted writes, of the accounts remove selects.
func (s *RecentStore) Prune(remove func(username string) bool) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	entries, err := s.fs.ReadDir(s.dir)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return err
	}
	var failures []error
	for _, entry := range entries {
		encoded, ok := strings.CutSuffix(strings.TrimSuffix(entry.Name(), ".tmp"), ".json")
		username, err := hex.DecodeString(encoded)
		if !ok || err != nil || len(username) == 0 || !entry.Type().IsRegular() || !remove(string(username)) {
			continue
		}
		if err := s.fs.Remove(filepath.Join(s.dir, entry.Name())); err != nil {
			failures = append(failures, err)
		}
	}
	return errors.Join(failures...)
}

func (s *RecentStore) readLocked(username string) ([]recentRecord, error) {
	data, err := s.fs.ReadFile(s.file(username))
	if errors.Is(err, fs.ErrNotExist) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	var records []recentRecord
	if err := json.Unmarshal(data, &records); err != nil {
		// A damaged list would fail every request; the next write replaces it.
		log.Warn().Err(err).Str("path", s.file(username)).Msg("Recent files list is unreadable; treating it as empty")
		return nil, nil
	}
	return records, nil
}

// writeLocked replaces the list atomically; an empty list removes the file.
func (s *RecentStore) writeLocked(username string, records []recentRecord) error {
	path := s.file(username)
	if len(records) == 0 {
		if err := s.fs.Remove(path); err != nil && !errors.Is(err, fs.ErrNotExist) {
			return err
		}
		return nil
	}
	data, err := json.Marshal(records)
	if err != nil {
		return err
	}
	if err := s.fs.MkdirAll(s.dir, 0755); err != nil {
		return err
	}
	if err := s.fs.WriteFile(path+".tmp", data, 0600); err != nil {
		return err
	}
	return s.fs.Rename(path+".tmp", path)
}

// Usernames are hex-encoded so they can never form a path.
func (s *RecentStore) file(username string) string {
	return filepath.Join(s.dir, hex.EncodeToString([]byte(username))+".json")
}

// RecentFiles is the store seen through one filesystem view. In NAS mode each
// account has its own, so an entry shows only while that account can read it.
type RecentFiles struct {
	store  *RecentStore
	fs     filesystem.FS
	mounts *mounts
	authz  Authorizer
}

func NewRecentFiles(store *RecentStore, fsys filesystem.FS, mountPoints []model.MountPoint) *RecentFiles {
	return &RecentFiles{store: store, fs: fsys, mounts: newMounts(fsys, fixedMounts(mountPoints))}
}

// NewRecentFilesWithAuth constructs RecentFiles backed by a dynamic mount provider and Authorizer.
func NewRecentFilesWithAuth(store *RecentStore, fsys filesystem.FS, mountList func() []model.MountPoint, authz Authorizer) *RecentFiles {
	return &RecentFiles{store: store, fs: fsys, mounts: newMounts(fsys, mountList), authz: authz}
}

// List returns the readable files, newest first. Only an entry whose file was
// deleted is dropped from storage. Any other failure hides the entry, since it
// can pass: a mount that is missing now, an unmounted drive whose mount point
// stays, or a permission.
func (r *RecentFiles) List(ctx context.Context, username string) ([]model.RecentFile, error) {
	records, err := r.store.list(username)
	if err != nil {
		return nil, err
	}
	files := make([]model.RecentFile, 0, len(records))
	var gone []recentRecord
	for _, record := range records {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		if IsTrashReservedPath(record.Path) {
			continue
		}
		if r.authz != nil && !r.authz.CanSeePath(username, record.Path) {
			continue
		}
		info, err := r.regularFile(record.Path)
		if err == nil {
			files = append(files, model.RecentFile{FileInfo: *info, UsedAt: record.UsedAt})
		} else if errors.Is(err, ErrPathNotFound) && r.deleted(record) {
			gone = append(gone, record)
		}
	}
	if len(gone) > 0 {
		if err := r.store.forget(username, gone); err != nil {
			return nil, err
		}
	}
	// Read each folder's list once, without keeping all lists in memory.
	folders := make(map[string][]int)
	for i, file := range files {
		parent := virtualParent(file.Path)
		folders[parent] = append(folders[parent], i)
	}
	for parent, indices := range folders {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		_, dir, err := r.mounts.resolve(parent, readExisting)
		if err != nil {
			continue
		}
		listed := filesystem.HiddenNames(r.fs, dir)
		for _, i := range indices {
			_, files[i].Hidden = listed[files[i].Name]
		}
	}
	return files, nil
}

// Record marks files as used now, the last path newest. Folders, special files
// and unreadable files are skipped; any path that does not resolve refuses the
// whole request.
func (r *RecentFiles) Record(ctx context.Context, username string, paths []string) error {
	if len(paths) == 0 || len(paths) > config.RecentFilesLimit {
		return ErrInvalidRecentFiles
	}
	kept := make([]recentRecord, 0, len(paths))
	for _, path := range paths {
		if err := ctx.Err(); err != nil {
			return err
		}
		if IsTrashReservedPath(path) {
			return ErrPathNotFound
		}
		if r.authz != nil && !r.authz.CanSeePath(username, path) {
			return ErrPermissionDenied
		}
		info, err := r.regularFile(path)
		if errors.Is(err, errNotRecordable) {
			continue
		}
		if err != nil {
			return err
		}
		record := recentRecord{Path: info.Path}
		if device, known, err := r.folderDevice(virtualParent(info.Path)); err == nil && known {
			record.Device = device
		}
		kept = append(kept, record)
	}
	if len(kept) == 0 {
		return nil
	}
	return r.store.add(username, kept)
}

// Clear forgets every recent file of the account.
func (r *RecentFiles) Clear(username string) error {
	return r.store.Clear(username)
}

// deleted reports whether a missing file was deleted rather than cut off: the
// nearest folder above it that still exists is on the device its folder was on
// when it was used. An unmounted drive leaves its mount point, empty or with
// stray files, on another device, so its entries are kept until it returns.
// Without both devices nothing tells the two apart, so the entry is kept.
func (r *RecentFiles) deleted(record recentRecord) bool {
	if record.Device == 0 {
		return false
	}
	for folder := virtualParent(record.Path); folder != ""; folder = virtualParent(folder) {
		device, known, err := r.folderDevice(folder)
		if errors.Is(err, ErrPathNotFound) {
			continue
		}
		// A missing mount root fails resolve with a plain not-exist error, which keeps the entry.
		if err != nil {
			return false
		}
		return known && device == record.Device
	}
	return false
}

// folderDevice returns the device of a virtual folder; known is false when the filesystem does not say.
func (r *RecentFiles) folderDevice(folder string) (device uint64, known bool, err error) {
	_, fsFolder, err := r.mounts.resolve(folder, readExisting)
	if err != nil {
		return 0, false, err
	}
	info, err := r.fs.Stat(fsFolder)
	if err != nil {
		return 0, false, err
	}
	id, known := filesystem.IDOf(info)
	return id.Device, known, nil
}

// virtualParent is the folder holding a clean virtual path, or "" above a mount's name.
func virtualParent(path string) string {
	parent := pathpkg.Dir(path)
	if parent == "." || parent == "/" {
		return ""
	}
	return parent
}

// regularFile describes the file at a virtual path, which mounts.resolve confines.
func (r *RecentFiles) regularFile(path string) (*model.FileInfo, error) {
	_, fsPath, err := r.mounts.resolve(path, readExisting)
	if err != nil {
		return nil, err
	}
	info, err := r.fs.Stat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return nil, ErrPathNotFound
		}
		return nil, err
	}
	if !info.Mode().IsRegular() {
		return nil, errNotRecordable
	}
	// Opening checks read access with the account's identity, which a stat does not.
	// O_NONBLOCK keeps a FIFO swapped in after the stat from blocking the request.
	opened, err := r.fs.OpenFile(fsPath, os.O_RDONLY|syscall.O_NONBLOCK, 0)
	if errors.Is(err, fs.ErrPermission) {
		return nil, errNotRecordable
	}
	if err != nil {
		return nil, err
	}
	_ = opened.Close()
	// One spelling per file, so a second use replaces the first.
	clean := strings.TrimPrefix(pathpkg.Clean("/"+path), "/")
	file := fileutil.ToFileInfo(pathpkg.Base(clean), clean, info)
	return &file, nil
}
