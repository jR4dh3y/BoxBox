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
	PayloadPath     string `json:"payloadPath"`
	StoredInDataDir bool   `json:"storedInDataDir,omitempty"`
}

type trashIndexData struct {
	Version int                    `json:"version"`
	Items   map[string]trashRecord `json:"items"`
}

// TrashService manages bounded per-mount server Trash with expiry, byte budgets,
// non-overwriting restore, and strict isolation from normal listings/search/shares.
type TrashService struct {
	fs          filesystem.FS
	userFiles   func(account string) (filesystem.FS, error)
	nasAccounts func() []string
	dataDir     string
	indexPath   string
	mounts      *MountRegistry
	authz       Authorizer
	now         func() time.Time

	// changes hears of moves into and out of Trash, for the catalog.
	changes FileChanges

	mu     sync.Mutex
	items  map[string]trashRecord
	stopCh chan struct{}
	wg     sync.WaitGroup
}

// SetUserFiles configures per-account filesystem access (e.g., NAS workers) for user file
// operations while keeping Trash index metadata server-owned on t.fs.
func (t *TrashService) SetUserFiles(fn func(account string) (filesystem.FS, error)) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.userFiles = fn
}

// SetChanges tells changes of every item moved into or out of Trash.
func (t *TrashService) SetChanges(changes FileChanges) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.changes = changes
}

func (t *TrashService) changed(virtualPath string) {
	if t.changes != nil {
		t.changes.Changed(virtualPath)
	}
}

// SetNASAccounts supplies the currently mapped NAS account names so background Trash cleanup
// can fall back to a mapped owner worker when a former user's NAS mapping has been removed.
func (t *TrashService) SetNASAccounts(fn func() []string) {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.nasAccounts = fn
}

func (t *TrashService) userFS(username string) (filesystem.FS, error) {
	if t.userFiles == nil {
		return t.fs, nil
	}
	return t.userFiles(username)
}

func (t *TrashService) payloadFSForRecord(rec trashRecord, actor string) (filesystem.FS, error) {
	if rec.StoredInDataDir ||
		pathWithinRoot(filepath.Join(t.dataDir, "trash"), rec.PayloadPath) ||
		pathWithinRoot(filepath.Join(resolveMountRealRoot(t.fs, t.dataDir), "trash"), rec.PayloadPath) {
		return t.fs, nil
	}
	if t.userFiles == nil {
		return t.fs, nil
	}
	if rec.DeletedBy != "" {
		if fsys, err := t.userFiles(rec.DeletedBy); err == nil {
			return fsys, nil
		}
	}
	// If the original deleter's NAS mapping was removed, let the authorized actor (e.g. a mapped owner)
	// or a mapped owner worker during background cleanup access the mount-stored payload.
	if actor != "" && actor != rec.DeletedBy {
		if fsys, err := t.userFiles(actor); err == nil {
			return fsys, nil
		}
	}
	if t.nasAccounts != nil {
		for _, acct := range t.nasAccounts() {
			if t.authz != nil && !t.authz.IsOwner(acct) {
				continue
			}
			if fsys, err := t.userFiles(acct); err == nil {
				return fsys, nil
			}
		}
	}
	return nil, ErrNoFileAccess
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
	if _, err := t.userFS(username); err != nil {
		return nil, err
	}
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
	ufs, err := t.userFS(username)
	if err != nil {
		return nil, err
	}
	m := newMounts(ufs, t.mounts.EffectiveMounts)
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
		if err := m.requireWritablePath(realPath, true); err != nil {
			return nil, err
		}
		if t.authz != nil {
			if err := t.authz.CheckPath(ctx, username, clean, realPath, ActionDelete); err != nil {
				return nil, err
			}
		}
		info, err := ufs.Lstat(realPath)
		if err != nil {
			if errors.Is(err, fs.ErrNotExist) {
				return nil, ErrPathNotFound
			}
			return nil, err
		}
		mountRoot := resolveMountRealRoot(ufs, mp.Path)
		absReal, err := filepath.Abs(realPath)
		if err != nil {
			return nil, err
		}
		if absReal == mountRoot {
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

		size, err := computeEntrySize(ufs, realPath, info)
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
		id := uuid.New().String()
		payloadDir := filepath.Join(mountRoot, model.TrashStorageDirName)
		payloadFS := ufs
		storedInDataDir := false
		if err := ensureConfinedRealDir(ufs, mountRoot, payloadDir); err != nil {
			// Fallback into server data dir when the mount root forbids creating a safe .boxbox-trash.
			resolvedDataDir := resolveMountRealRoot(t.fs, t.dataDir)
			payloadDir = filepath.Join(resolvedDataDir, "trash", "blobs")
			if err2 := t.fs.MkdirAll(payloadDir, 0o700); err2 != nil {
				t.mu.Unlock()
				return nil, err2
			}
			if err2 := ensureConfinedRealDir(t.fs, resolvedDataDir, payloadDir); err2 != nil {
				t.mu.Unlock()
				return nil, err2
			}
			payloadFS = t.fs
			storedInDataDir = true
		}
		payloadPath := filepath.Join(payloadDir, id)
		absPayload, err := filepath.Abs(payloadPath)
		if err != nil || pathWithinRoot(absReal, absPayload) {
			t.mu.Unlock()
			return nil, ErrInvalidOperation
		}
		if err := movePathAcrossFS(ufs, payloadFS, realPath, payloadPath); err != nil {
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
			TrashItem:       item,
			PayloadPath:     payloadPath,
			StoredInDataDir: storedInDataDir,
		}
		// Persist the new index record BEFORE deleting any older items so a failed save never
		// erases older recoverable Trash items; roll back the new move on save failure without
		// replacing any concurrently recreated file.
		if saveErr := t.saveIndexLocked(); saveErr != nil {
			delete(t.items, id)
			if rollbackErr := movePathNoReplace(payloadFS, ufs, payloadPath, realPath); rollbackErr != nil {
				log.Error().Err(rollbackErr).Str("path", clean).Msg("Failed to roll back Trash move after index save error")
			}
			t.mu.Unlock()
			return nil, saveErr
		}
		purged, _ := t.purgeExpiredLocked()
		evicted, withinBudget, _ := t.enforceMountBudgetLocked(mp.Name, policy, 0, id)
		if !withinBudget {
			// Older items could not be evicted to make room; roll back without replacing any
			// concurrently recreated path, and keep the recovery entry indexed if rollback fails.
			if rollbackErr := movePathNoReplace(payloadFS, ufs, payloadPath, realPath); rollbackErr == nil {
				delete(t.items, id)
				if rbSaveErr := t.saveIndexLocked(); rbSaveErr != nil {
					log.Warn().Err(rbSaveErr).Str("mount", mp.Name).Msg("Could not persist Trash index after budget rollback")
				}
				t.mu.Unlock()
				res.RecoveryUnavailable = append(res.RecoveryUnavailable, model.TrashUnavailableOp{
					Path:   clean,
					Size:   size,
					Reason: fmt.Sprintf("Older Trash items on %s could not be evicted to free %s within the %s budget. Confirm permanent deletion to remove this item.", mp.Name, formatHumanBytes(size), formatHumanBytes(policy.MaxBytes)),
				})
				continue
			} else {
				log.Warn().Err(rollbackErr).Str("path", clean).Msg("Could not roll back Trash move after budget eviction failure; keeping Trash record")
			}
		}
		if purged || evicted {
			if evictSaveErr := t.saveIndexLocked(); evictSaveErr != nil {
				log.Warn().Err(evictSaveErr).Str("mount", mp.Name).Msg("Could not persist post-eviction Trash index")
			}
		}
		t.changed(clean)
		t.mu.Unlock()
		res.Items = append(res.Items, item)
	}
	return res, nil
}

// Restore puts a trashed item back to its original path, enforcing conflict choices and never silently overwriting.
func (t *TrashService) Restore(ctx context.Context, username, id string, conflict model.TrashRestoreConflict) (*model.TrashRestoreResult, error) {
	if conflict == "" {
		conflict = model.TrashConflictFail
	}
	ufs, err := t.userFS(username)
	if err != nil {
		return nil, err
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

	m := newMounts(ufs, t.mounts.EffectiveMounts)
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
	if err := ufs.MkdirAll(parentDir, 0o755); err != nil {
		return nil, err
	}

	restoredVirtual := rec.OriginalPath
	renamed := false
	if _, statErr := ufs.Lstat(destReal); statErr == nil {
		switch conflict {
		case model.TrashConflictFail:
			return nil, ErrTrashConflict
		case model.TrashConflictKeepBoth:
			destReal, restoredVirtual = nextAvailableRestorePath(ufs, destReal, rec.OriginalPath)
			renamed = true
		case model.TrashConflictReplace:
			if err := m.requireWritablePath(destReal, true); err != nil {
				return nil, err
			}
			if err := ufs.RemoveAll(destReal); err != nil {
				return nil, err
			}
		default:
			return nil, ErrInvalidOperation
		}
	}

	// Re-verify confinement against the resolved mount root before moving payload back.
	mountRoot := resolveMountRealRoot(ufs, mp.Path)
	if !pathWithinRoot(mountRoot, destReal) {
		return nil, ErrPermissionDenied
	}
	payloadFS, err := t.payloadFSForRecord(rec, username)
	if err != nil {
		return nil, err
	}
	if err := movePathAcrossFS(payloadFS, ufs, rec.PayloadPath, destReal); err != nil {
		return nil, err
	}
	t.changed(restoredVirtual)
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
	if _, err := t.userFS(username); err != nil {
		return err
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	rec, ok := t.items[id]
	if !ok {
		return ErrTrashNotFound
	}
	if t.authz != nil && !t.authz.IsOwner(username) && rec.DeletedBy != username {
		return ErrPermissionDenied
	}
	payloadFS, err := t.payloadFSForRecord(rec, username)
	if err != nil {
		return err
	}
	if err := removeTrashPayload(payloadFS, rec.PayloadPath); err != nil {
		return err
	}
	delete(t.items, id)
	return t.saveIndexLocked()
}

// Empty permanently removes all Trash items visible to username.
func (t *TrashService) Empty(ctx context.Context, username string) (int, error) {
	if _, err := t.userFS(username); err != nil {
		return 0, err
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	isOwner := t.authz == nil || t.authz.IsOwner(username)
	removed := 0
	var firstErr error
	for id, rec := range t.items {
		if !isOwner && rec.DeletedBy != username {
			continue
		}
		payloadFS, err := t.payloadFSForRecord(rec, username)
		if err != nil {
			if firstErr == nil {
				firstErr = err
			}
			continue
		}
		if err := removeTrashPayload(payloadFS, rec.PayloadPath); err != nil {
			if firstErr == nil {
				firstErr = err
			}
			continue
		}
		delete(t.items, id)
		removed++
	}
	if removed > 0 {
		if err := t.saveIndexLocked(); err != nil {
			return removed, err
		}
	}
	return removed, firstErr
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
	_, purgeErr := t.purgeExpiredLocked()
	_, _, evictErr := t.enforceMountBudgetLocked(mountName, policy, 0, "")
	saveErr := t.saveIndexLocked()
	if saveErr != nil {
		return saveErr
	}
	if purgeErr != nil {
		return purgeErr
	}
	return evictErr
}

func (t *TrashService) purgeExpired() {
	t.mu.Lock()
	defer t.mu.Unlock()
	if changed, _ := t.purgeExpiredLocked(); changed {
		if err := t.saveIndexLocked(); err != nil {
			log.Warn().Err(err).Msg("Could not persist Trash expiry cleanup")
		}
	}
}

func (t *TrashService) purgeExpiredLocked() (bool, error) {
	now := t.now().UTC()
	changed := false
	var firstErr error
	for id, rec := range t.items {
		if !now.Before(rec.ExpiresAt) {
			payloadFS, err := t.payloadFSForRecord(rec, "")
			if err != nil {
				log.Warn().Err(err).Str("id", id).Msg("Could not select filesystem for expired Trash item")
				if firstErr == nil {
					firstErr = err
				}
				continue
			}
			if err := removeTrashPayload(payloadFS, rec.PayloadPath); err != nil {
				log.Warn().Err(err).Str("id", id).Msg("Could not remove expired Trash payload; keeping record for retry")
				if firstErr == nil {
					firstErr = err
				}
				continue
			}
			delete(t.items, id)
			changed = true
		}
	}
	return changed, firstErr
}

// enforceMountBudgetLocked evicts oldest items on mountName until totalBytes + reserveBytes <= policy.MaxBytes.
// It never evicts protectID and reports whether sufficient budget capacity is available after eviction.
func (t *TrashService) enforceMountBudgetLocked(mountName string, policy model.TrashPolicy, reserveBytes int64, protectID string) (bool, bool, error) {
	mountItems := make([]trashRecord, 0)
	var totalBytes int64
	for _, rec := range t.items {
		if rec.MountName == mountName {
			mountItems = append(mountItems, rec)
			totalBytes += rec.Size
		}
	}
	changed := false
	var firstErr error
	if !policy.Enabled || policy.MaxBytes <= 0 {
		for _, rec := range mountItems {
			if rec.ID == protectID {
				continue
			}
			payloadFS, err := t.payloadFSForRecord(rec, "")
			if err != nil {
				log.Warn().Err(err).Str("id", rec.ID).Msg("Could not select filesystem for Trash eviction")
				if firstErr == nil {
					firstErr = err
				}
				continue
			}
			if err := removeTrashPayload(payloadFS, rec.PayloadPath); err != nil {
				log.Warn().Err(err).Str("id", rec.ID).Msg("Could not remove Trash payload during policy eviction; keeping record")
				if firstErr == nil {
					firstErr = err
				}
				continue
			}
			delete(t.items, rec.ID)
			totalBytes -= rec.Size
			changed = true
		}
		return changed, false, firstErr
	}
	targetMax := policy.MaxBytes - reserveBytes
	if targetMax < 0 {
		return false, false, nil
	}
	if totalBytes <= targetMax {
		return false, true, nil
	}
	slices.SortFunc(mountItems, func(a, b trashRecord) int {
		return a.DeletedAt.Compare(b.DeletedAt)
	})
	for _, rec := range mountItems {
		if totalBytes <= targetMax {
			break
		}
		if rec.ID == protectID {
			continue
		}
		payloadFS, err := t.payloadFSForRecord(rec, "")
		if err != nil {
			log.Warn().Err(err).Str("id", rec.ID).Msg("Could not select filesystem for Trash budget eviction")
			if firstErr == nil {
				firstErr = err
			}
			continue
		}
		if err := removeTrashPayload(payloadFS, rec.PayloadPath); err != nil {
			log.Warn().Err(err).Str("id", rec.ID).Msg("Could not evict Trash payload; keeping record and byte count")
			if firstErr == nil {
				firstErr = err
			}
			continue
		}
		delete(t.items, rec.ID)
		totalBytes -= rec.Size
		changed = true
	}
	return changed, totalBytes <= targetMax, firstErr
}

func removeTrashPayload(fsys filesystem.FS, payloadPath string) error {
	err := fsys.RemoveAll(payloadPath)
	if err == nil || errors.Is(err, fs.ErrNotExist) {
		return nil
	}
	if _, statErr := fsys.Lstat(payloadPath); errors.Is(statErr, fs.ErrNotExist) {
		return nil
	}
	return err
}

func resolveMountRealRoot(fsys filesystem.FS, mountPath string) string {
	cleaned := filepath.Clean(mountPath)
	if resolved, err := fsys.EvalSymlinks(cleaned); err == nil {
		if abs, err := filepath.Abs(resolved); err == nil {
			return abs
		}
		return filepath.Clean(resolved)
	}
	if abs, err := filepath.Abs(cleaned); err == nil {
		return abs
	}
	return cleaned
}

// ensureConfinedRealDir ensures dir exists as a real (non-symlink) directory confined inside root.
func ensureConfinedRealDir(fsys filesystem.FS, root, dir string) error {
	info, err := fsys.Lstat(dir)
	if errors.Is(err, fs.ErrNotExist) {
		if mkErr := fsys.Mkdir(dir, 0o700); mkErr != nil && !errors.Is(mkErr, fs.ErrExist) {
			return mkErr
		}
		info, err = fsys.Lstat(dir)
	}
	if err != nil {
		return err
	}
	if info.Mode()&os.ModeSymlink != 0 || !info.IsDir() {
		return ErrPermissionDenied
	}
	resolved, err := fsys.EvalSymlinks(dir)
	if err != nil {
		return err
	}
	absResolved, err := filepath.Abs(resolved)
	if err != nil {
		return err
	}
	absDir, err := filepath.Abs(dir)
	if err != nil {
		return err
	}
	if absResolved != absDir || !pathWithinRoot(root, absResolved) {
		return ErrPermissionDenied
	}
	return nil
}

func computeEntrySize(fsys filesystem.FS, rootPath string, info fs.FileInfo) (int64, error) {
	if info.Mode()&os.ModeSymlink != 0 {
		return info.Size(), nil
	}
	if !info.IsDir() {
		return info.Size(), nil
	}
	var total int64
	entries, err := fsys.ReadDir(rootPath)
	if err != nil {
		return 0, err
	}
	for _, entry := range entries {
		childPath := filepath.Join(rootPath, entry.Name())
		childInfo, err := fsys.Lstat(childPath)
		if err != nil {
			return 0, err
		}
		childSize, err := computeEntrySize(fsys, childPath, childInfo)
		if err != nil {
			return 0, err
		}
		total += childSize
	}
	return total, nil
}

func movePathAcrossFS(srcFS, dstFS filesystem.FS, src, dst string) error {
	if srcFS == dstFS {
		if err := srcFS.Rename(src, dst); err == nil {
			return nil
		}
	}
	info, err := srcFS.Lstat(src)
	if err != nil {
		return err
	}
	if err := copyEntryPreservingLinks(srcFS, dstFS, src, dst, info, false); err != nil {
		_ = dstFS.RemoveAll(dst)
		return err
	}
	if info.IsDir() {
		return srcFS.RemoveAll(src)
	}
	return srcFS.Remove(src)
}

// movePathNoReplace moves src back to dst without ever overwriting an existing entry at dst.
// Unlike movePathAcrossFS, it never removes a pre-existing dst on failure.
func movePathNoReplace(srcFS, dstFS filesystem.FS, src, dst string) error {
	if srcFS == dstFS {
		err := srcFS.RenameNoReplace(src, dst)
		if err == nil {
			return nil
		}
		if errors.Is(err, fs.ErrExist) || errors.Is(err, os.ErrExist) {
			return err
		}
	}
	info, err := srcFS.Lstat(src)
	if err != nil {
		return err
	}
	if err := copyEntryPreservingLinks(srcFS, dstFS, src, dst, info, true); err != nil {
		return err
	}
	if info.IsDir() {
		return srcFS.RemoveAll(src)
	}
	return srcFS.Remove(src)
}

func copyEntryPreservingLinks(srcFS, dstFS filesystem.FS, src, dst string, info fs.FileInfo, noReplace bool) error {
	mode := info.Mode()
	switch {
	case mode&os.ModeSymlink != 0:
		target, err := srcFS.Readlink(src)
		if err != nil {
			return err
		}
		return dstFS.Symlink(target, dst)
	case info.IsDir():
		return copyDirRecursive(srcFS, dstFS, src, dst, mode, noReplace)
	case mode.IsRegular():
		return copySingleFile(srcFS, dstFS, src, dst, mode, noReplace)
	default:
		return ErrInvalidOperation
	}
}

func copySingleFile(srcFS, dstFS filesystem.FS, src, dst string, mode fs.FileMode, noReplace bool) error {
	in, err := srcFS.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	flags := os.O_WRONLY | os.O_CREATE | os.O_TRUNC
	if noReplace {
		flags = os.O_WRONLY | os.O_CREATE | os.O_EXCL
	}
	out, err := dstFS.OpenFile(dst, flags, mode.Perm())
	if err != nil {
		return err
	}
	_, copyErr := io.Copy(out, in)
	closeErr := out.Close()
	if copyErr != nil {
		if noReplace {
			_ = dstFS.Remove(dst)
		}
		return copyErr
	}
	if closeErr != nil {
		if noReplace {
			_ = dstFS.Remove(dst)
		}
		return closeErr
	}
	return nil
}

func copyDirRecursive(srcFS, dstFS filesystem.FS, src, dst string, mode fs.FileMode, noReplace bool) error {
	if noReplace {
		if err := dstFS.Mkdir(dst, mode.Perm()|0o700); err != nil {
			return err
		}
	} else {
		if err := dstFS.MkdirAll(dst, mode.Perm()|0o700); err != nil {
			return err
		}
	}
	entries, err := srcFS.ReadDir(src)
	if err != nil {
		if noReplace {
			_ = dstFS.RemoveAll(dst)
		}
		return err
	}
	for _, entry := range entries {
		s := filepath.Join(src, entry.Name())
		d := filepath.Join(dst, entry.Name())
		childInfo, err := srcFS.Lstat(s)
		if err != nil {
			if noReplace {
				_ = dstFS.RemoveAll(dst)
			}
			return err
		}
		if err := copyEntryPreservingLinks(srcFS, dstFS, s, d, childInfo, noReplace); err != nil {
			if noReplace {
				_ = dstFS.RemoveAll(dst)
			}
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
