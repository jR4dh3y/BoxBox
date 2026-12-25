package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"
	"uuid"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/rs/zerolog/log"
)

var (
	ErrTrashNotFound = errors.New("trash item not found")
)

type trashRecord struct {
	model.TrashItem
	PayloadPath string `json:"payloadPath"`
}

type trashIndexData struct {
	Version int                    `json:"version"`
	Items   map[string]trashRecord `json:"items"`
}

// TrashService manages bounded per-mount server Trash with expiry, byte budgets,
// non-overwriting restore, and strict isolation from normal listings/search/shares.
type TrashService struct {
	fs        filesystem.FS
	dataDir   string
	indexPath string
	mounts    *MountRegistry
	authz     Authorizer
	now       func() time.Time

	mu     sync.Mutex
	items  map[string]trashRecord
	stopCh chan struct{}
	wg     sync.WaitGroup
}

// NewTrashService initializes bounded server Trash and loads its index.
func NewTrashService(fsys filesystem.FS, dataDir string, mounts *MountRegistry, authz Authorizer) (*TrashService, error) {
	if dataDir == "" {
		dataDir = config.DefaultDataDir
	}
	t := &TrashService{
		fs:        fsys,
		dataDir:   dataDir,
		indexPath: filepath.Join(dataDir, config.TrashIndexFileName),
		mounts:    mounts,
		authz:     authz,
		now:       time.Now,
		items:     make(map[string]trashRecord),
		stopCh:    make(chan struct{}),
	}
	if err := t.loadIndexLocked(); err != nil {
		return nil, err
	}
	return t, nil
}

// StartCleanup periodically removes expired Trash items.
func (t *TrashService) StartCleanup(ctx context.Context) {
	t.wg.Add(1)
	go func() {
		defer t.wg.Done()
		t.purgeExpired()
		ticker := time.NewTicker(config.TrashCleanupInterval)
		defer ticker.Stop()
		for {
			select {
			case <-ctx.Done():
				return
			case <-t.stopCh:
				return
			case <-ticker.C:
				t.purgeExpired()
			}
		}
	}()
}

// StopCleanup stops background Trash expiry cleanup.
func (t *TrashService) StopCleanup() {
	select {
	case <-t.stopCh:
	default:
		close(t.stopCh)
	}
	t.wg.Wait()
}

// List returns non-expired Trash items visible to username, newest first.
func (t *TrashService) List(ctx context.Context, username string) ([]model.TrashItem, error) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.purgeExpiredLocked()

	isOwner := t.authz == nil || t.authz.IsOwner(username)
	out := make([]model.TrashItem, 0, len(t.items))
	for _, rec := range t.items {
		if !isOwner {
			if rec.DeletedBy != username {
				continue
			}
			if t.authz != nil && !t.authz.CanSeePath(username, rec.OriginalPath) {
				continue
			}
		}
		out = append(out, rec.TrashItem)
	}
	slices.SortFunc(out, func(a, b model.TrashItem) int {
		return b.DeletedAt.Compare(a.DeletedAt)
	})
	return out, nil
}

// MoveToTrash moves one or more virtual paths into bounded server Trash.
// Items that cannot fit in the mount's Trash policy are returned in RecoveryUnavailable
// with an explicit reason so the caller can confirm permanent deletion.
func (t *TrashService) MoveToTrash(ctx context.Context, username string, paths []string) (*model.TrashMoveResult, error) {
	if len(paths) == 0 {
		return nil, ErrInvalidOperation
	}
	m := newMounts(t.fs, t.mounts.EffectiveMounts)
	res := &model.TrashMoveResult{
		Items:               make([]model.TrashItem, 0, len(paths)),
		RecoveryUnavailable: make([]model.TrashUnavailableOp, 0),
	}

	for _, rawPath := range paths {
		clean := model.NormalizeGrantPath(rawPath)
		if clean == "" || IsTrashReservedPath(clean) {
			return nil, ErrPathNotFound
		}
		mp, realPath, err := m.resolve(clean, writeEntry)
		if err != nil {
			return nil, err
		}
		if t.authz != nil {
			if err := t.authz.CheckPath(ctx, username, clean, realPath, ActionDelete); err != nil {
				return nil, err
			}
		}
		info, err := t.fs.Lstat(realPath)
		if err != nil {
			if errors.Is(err, fs.ErrNotExist) {
				return nil, ErrPathNotFound
			}
			return nil, err
		}
		if realPath == mp.Path {
			return nil, ErrInvalidOperation
		}

		policy := t.mounts.TrashPolicyFor(mp.Name)
		if !policy.Enabled || policy.RetentionDays == 0 || policy.MaxBytes == 0 {
			res.RecoveryUnavailable = append(res.RecoveryUnavailable, model.TrashUnavailableOp{
				Path:   clean,
				Reason: fmt.Sprintf("Trash is turned off for %s. Confirm permanent deletion to remove this item.", mp.Name),
			})
			continue
		}

		size, err := computeEntrySize(t.fs, realPath, info)
		if err != nil {
			return nil, err
		}
		if size > policy.MaxBytes {
			res.RecoveryUnavailable = append(res.RecoveryUnavailable, model.TrashUnavailableOp{
				Path:   clean,
				Size:   size,
				Reason: fmt.Sprintf("Item size (%s) exceeds the %s Trash budget (%s). Confirm permanent deletion to remove it.", formatHumanBytes(size), mp.Name, formatHumanBytes(policy.MaxBytes)),
			})
			continue
		}

		t.mu.Lock()
		t.purgeExpiredLocked()
		id := uuid.New().String()
		payloadDir := filepath.Join(mp.Path, model.TrashStorageDirName)
		payloadPath := filepath.Join(payloadDir, id)
		if err := t.fs.MkdirAll(payloadDir, 0o700); err != nil {
			// Fallback into server data dir when the mount root forbids creating .boxbox-trash.
			payloadDir = filepath.Join(t.dataDir, "trash", "blobs")
			payloadPath = filepath.Join(payloadDir, id)
			if err2 := t.fs.MkdirAll(payloadDir, 0o700); err2 != nil {
				t.mu.Unlock()
				return nil, err2
			}
		}
		if err := movePathAcrossFS(t.fs, realPath, payloadPath); err != nil {
			t.mu.Unlock()
			return nil, err
		}

		now := t.now().UTC()
		item := model.TrashItem{
			ID:           id,
			MountName:    mp.Name,
			OriginalPath: clean,
			Name:         info.Name(),
			IsDir:        info.IsDir(),
			Size:         size,
			DeletedBy:    username,
			DeletedAt:    now,
			ExpiresAt:    now.Add(time.Duration(policy.RetentionDays) * 24 * time.Hour),
		}
		t.items[id] = trashRecord{
			TrashItem:   item,
			PayloadPath: payloadPath,
		}
		t.enforceMountBudgetLocked(mp.Name, policy)
		saveErr := t.saveIndexLocked()
		t.mu.Unlock()
		if saveErr != nil {
			return nil, saveErr
		}
		res.Items = append(res.Items, item)
	}
	return res, nil
}

// Restore puts a trashed item back to its original path, enforcing conflict choices and never silently overwriting.
func (t *TrashService) Restore(ctx context.Context, username, id string, conflict model.TrashRestoreConflict) (*model.TrashRestoreResult, error) {
	if conflict == "" {
		conflict = model.TrashConflictFail
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	t.purgeExpiredLocked()

	rec, ok := t.items[id]
	if !ok {
		return nil, ErrTrashNotFound
	}
	isOwner := t.authz == nil || t.authz.IsOwner(username)
	if !isOwner && rec.DeletedBy != username {
		return nil, ErrPermissionDenied
	}

	m := newMounts(t.fs, t.mounts.EffectiveMounts)
	mp, destReal, err := m.resolve(rec.OriginalPath, writeMaybeMissingEntry)
	if err != nil {
		return nil, err
	}
	if t.authz != nil {
		if err := t.authz.CheckPath(ctx, username, rec.OriginalPath, destReal, ActionEdit); err != nil {
			return nil, err
		}
	}

	// Ensure parent directory exists inside the mount.
	parentDir := filepath.Dir(destReal)
	if err := t.fs.MkdirAll(parentDir, 0o755); err != nil {
		return nil, err
	}

	restoredVirtual := rec.OriginalPath
	renamed := false
	if _, statErr := t.fs.Lstat(destReal); statErr == nil {
		switch conflict {
		case model.TrashConflictFail:
			return nil, ErrTrashConflict
		case model.TrashConflictKeepBoth:
			destReal, restoredVirtual = nextAvailableRestorePath(t.fs, destReal, rec.OriginalPath)
			renamed = true
		case model.TrashConflictReplace:
			if err := t.fs.RemoveAll(destReal); err != nil {
				return nil, err
			}
		default:
			return nil, ErrInvalidOperation
		}
	}

	// Re-verify confinement before moving payload back.
	if !pathWithinRoot(mp.Path, destReal) {
		return nil, ErrPermissionDenied
	}
	if err := movePathAcrossFS(t.fs, rec.PayloadPath, destReal); err != nil {
		return nil, err
	}
	delete(t.items, id)
	if err := t.saveIndexLocked(); err != nil {
		return nil, err
	}
	return &model.TrashRestoreResult{
		ID:           id,
		RestoredPath: restoredVirtual,
		Renamed:      renamed,
	}, nil
}

// DeletePermanent permanently removes one item from server Trash.
func (t *TrashService) DeletePermanent(ctx context.Context, username, id string) error {
	t.mu.Lock()
	defer t.mu.Unlock()
	rec, ok := t.items[id]
	if !ok {
		return ErrTrashNotFound
	}
	if t.authz != nil && !t.authz.IsOwner(username) && rec.DeletedBy != username {
		return ErrPermissionDenied
	}
	_ = t.fs.RemoveAll(rec.PayloadPath)
	delete(t.items, id)
	return t.saveIndexLocked()
}

// Empty permanently removes all Trash items visible to username.
func (t *TrashService) Empty(ctx context.Context, username string) (int, error) {
	t.mu.Lock()
	defer t.mu.Unlock()
	isOwner := t.authz == nil || t.authz.IsOwner(username)
	removed := 0
	for id, rec := range t.items {
		if !isOwner && rec.DeletedBy != username {
			continue
		}
		_ = t.fs.RemoveAll(rec.PayloadPath)
		delete(t.items, id)
		removed++
	}
	if err := t.saveIndexLocked(); err != nil {
		return removed, err
	}
	return removed, nil
}

// PreviewPolicy simulates how a proposed Trash policy would affect currently retained items on a mount.
func (t *TrashService) PreviewPolicy(mountName string, policy model.TrashPolicy) model.TrashPolicyPreview {
	t.mu.Lock()
	defer t.mu.Unlock()
	now := t.now().UTC()
	mountItems := make([]trashRecord, 0)
	var currentBytes int64
	for _, rec := range t.items {
		if rec.MountName == mountName {
			mountItems = append(mountItems, rec)
			currentBytes += rec.Size
		}
	}
	// Oldest deleted items are evicted first.
	slices.SortFunc(mountItems, func(a, b trashRecord) int {
		return a.DeletedAt.Compare(b.DeletedAt)
	})

	evictedItems := 0
	var evictedBytes int64
	remaining := make([]trashRecord, 0, len(mountItems))
	var remainingBytes int64

	for _, rec := range mountItems {
		if !policy.Enabled || policy.RetentionDays == 0 || policy.MaxBytes == 0 {
			evictedItems++
			evictedBytes += rec.Size
			continue
		}
		newExpiry := rec.DeletedAt.Add(time.Duration(policy.RetentionDays) * 24 * time.Hour)
		if !now.Before(newExpiry) {
			evictedItems++
			evictedBytes += rec.Size
			continue
		}
		remaining = append(remaining, rec)
		remainingBytes += rec.Size
	}

	idx := 0
	for remainingBytes > policy.MaxBytes && idx < len(remaining) {
		evictedItems++
		evictedBytes += remaining[idx].Size
		remainingBytes -= remaining[idx].Size
		idx++
	}
	return model.TrashPolicyPreview{
		MountName:      mountName,
		CurrentItems:   len(mountItems),
		CurrentBytes:   currentBytes,
		EvictedItems:   evictedItems,
		EvictedBytes:   evictedBytes,
		RemainingItems: len(remaining) - idx,
		RemainingBytes: remainingBytes,
	}
}

// EnforcePolicy applies an updated mount Trash policy immediately, updating expiries and evicting overflow.
func (t *TrashService) EnforcePolicy(mountName string, policy model.TrashPolicy) error {
	t.mu.Lock()
	defer t.mu.Unlock()
	for id, rec := range t.items {
		if rec.MountName != mountName {
			continue
		}
		rec.ExpiresAt = rec.DeletedAt.Add(time.Duration(policy.RetentionDays) * 24 * time.Hour)
		t.items[id] = rec
	}
	t.purgeExpiredLocked()
	t.enforceMountBudgetLocked(mountName, policy)
	return t.saveIndexLocked()
}

func (t *TrashService) purgeExpired() {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.purgeExpiredLocked() {
		if err := t.saveIndexLocked(); err != nil {
			log.Warn().Err(err).Msg("Could not persist Trash expiry cleanup")
		}
	}
}

func (t *TrashService) purgeExpiredLocked() bool {
	now := t.now().UTC()
	changed := false
	for id, rec := range t.items {
		if !now.Before(rec.ExpiresAt) {
			_ = t.fs.RemoveAll(rec.PayloadPath)
			delete(t.items, id)
			changed = true
		}
	}
	return changed
}

func (t *TrashService) enforceMountBudgetLocked(mountName string, policy model.TrashPolicy) {
	mountItems := make([]trashRecord, 0)
	var totalBytes int64
	for _, rec := range t.items {
		if rec.MountName == mountName {
			mountItems = append(mountItems, rec)
			totalBytes += rec.Size
		}
	}
	if !policy.Enabled || policy.MaxBytes <= 0 {
		for _, rec := range mountItems {
			_ = t.fs.RemoveAll(rec.PayloadPath)
			delete(t.items, rec.ID)
		}
		return
	}
	if totalBytes <= policy.MaxBytes {
		return
	}
	slices.SortFunc(mountItems, func(a, b trashRecord) int {
		return a.DeletedAt.Compare(b.DeletedAt)
	})
	for _, rec := range mountItems {
		if totalBytes <= policy.MaxBytes {
			break
		}
		_ = t.fs.RemoveAll(rec.PayloadPath)
		delete(t.items, rec.ID)
		totalBytes -= rec.Size
	}
}

func computeEntrySize(fsys filesystem.FS, rootPath string, info fs.FileInfo) (int64, error) {
	if !info.IsDir() {
		return info.Size(), nil
	}
	var total int64
	err := filepath.WalkDir(rootPath, func(p string, d fs.DirEntry, err error) error {
		if err != nil {
			return nil
		}
		if d.IsDir() {
			return nil
		}
		fi, err := d.Info()
		if err != nil {
			return nil
		}
		total += fi.Size()
		return nil
	})
	return total, err
}

func movePathAcrossFS(fsys filesystem.FS, src, dst string) error {
	if err := fsys.Rename(src, dst); err == nil {
		return nil
	}
	info, err := fsys.Lstat(src)
	if err != nil {
		return err
	}
	if info.IsDir() {
		if err := copyDirRecursive(fsys, src, dst); err != nil {
			_ = fsys.RemoveAll(dst)
			return err
		}
		return fsys.RemoveAll(src)
	}
	if err := copySingleFile(fsys, src, dst, info.Mode()); err != nil {
		_ = fsys.Remove(dst)
		return err
	}
	return fsys.Remove(src)
}

func copySingleFile(fsys filesystem.FS, src, dst string, mode fs.FileMode) error {
	in, err := fsys.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	out, err := fsys.OpenFile(dst, os.O_WRONLY|os.O_CREATE|os.O_TRUNC, mode.Perm())
	if err != nil {
		return err
	}
	_, copyErr := io.Copy(out, in)
	closeErr := out.Close()
	if copyErr != nil {
		return copyErr
	}
	return closeErr
}

func copyDirRecursive(fsys filesystem.FS, src, dst string) error {
	if err := fsys.MkdirAll(dst, 0o755); err != nil {
		return err
	}
	entries, err := fsys.ReadDir(src)
	if err != nil {
		return err
	}
	for _, entry := range entries {
		s := filepath.Join(src, entry.Name())
		d := filepath.Join(dst, entry.Name())
		if entry.IsDir() {
			if err := copyDirRecursive(fsys, s, d); err != nil {
				return err
			}
			continue
		}
		info, err := entry.Info()
		if err != nil {
			return err
		}
		if err := copySingleFile(fsys, s, d, info.Mode()); err != nil {
			return err
		}
	}
	return nil
}

func nextAvailableRestorePath(fsys filesystem.FS, realPath, virtualPath string) (string, string) {
	dirReal := filepath.Dir(realPath)
	dirVirtual := filepath.Dir(virtualPath)
	base := filepath.Base(realPath)
	ext := filepath.Ext(base)
	stem := strings.TrimSuffix(base, ext)
	if stem == "" {
		stem = base
		ext = ""
	}
	for i := 1; i <= 9999; i++ {
		candidateName := fmt.Sprintf("%s (restored %d)%s", stem, i, ext)
		candReal := filepath.Join(dirReal, candidateName)
		if _, err := fsys.Lstat(candReal); errors.Is(err, os.ErrNotExist) {
			candVirt := candidateName
			if dirVirtual != "." && dirVirtual != "" {
				candVirt = filepath.ToSlash(filepath.Join(dirVirtual, candidateName))
			}
			return candReal, candVirt
		}
	}
	fallback := fmt.Sprintf("%s-%s%s", stem, uuid.New().String()[:8], ext)
	return filepath.Join(dirReal, fallback), filepath.ToSlash(filepath.Join(dirVirtual, fallback))
}

func formatHumanBytes(n int64) string {
	const unit = 1024
	if n < unit {
		return fmt.Sprintf("%d B", n)
	}
	div, exp := int64(unit), 0
	for v := n / unit; v >= unit; v /= unit {
		div *= unit
		exp++
	}
	return fmt.Sprintf("%.1f %ciB", float64(n)/float64(div), "KMGTPE"[exp])
}

func (t *TrashService) loadIndexLocked() error {
	info, err := t.fs.Lstat(t.indexPath)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("inspect trash index: %w", err)
	}
	if !info.Mode().IsRegular() {
		return errors.New("trash index is not a regular file")
	}
	f, err := t.fs.Open(t.indexPath)
	if err != nil {
		return fmt.Errorf("open trash index: %w", err)
	}
	defer f.Close()
	var data trashIndexData
	if err := json.NewDecoder(f).Decode(&data); err != nil {
		return fmt.Errorf("decode trash index: %w", err)
	}
	if data.Items != nil {
		t.items = data.Items
	}
	return nil
}

func (t *TrashService) saveIndexLocked() error {
	dir := filepath.Dir(t.indexPath)
	if err := t.fs.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	tmp := t.indexPath + ".tmp." + uuid.New().String()
	f, err := t.fs.OpenFile(tmp, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return err
	}
	ok := false
	defer func() {
		if !ok {
			_ = t.fs.Remove(tmp)
		}
	}()
	payload := trashIndexData{
		Version: 1,
		Items:   t.items,
	}
	if err := json.NewEncoder(f).Encode(payload); err != nil {
		_ = f.Close()
		return err
	}
	if err := f.Sync(); err != nil {
		_ = f.Close()
		return err
	}
	if err := f.Close(); err != nil {
		return err
	}
	if err := t.fs.Rename(tmp, t.indexPath); err != nil {
		return err
	}
	ok = true
	_ = syncDirectory(t.fs, dir)
	return nil
}
