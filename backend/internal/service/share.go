package service

import (
	"context"
	"crypto/rand"
	"encoding/base64"
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"
	"uuid"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/validator"
	"github.com/rs/zerolog/log"
)

// Share service errors
var (
	// ErrShareNotFound is the uniform failure for unknown, expired, and revoked
	// share tokens so recipients cannot distinguish between them.
	ErrShareNotFound = errors.New("share not found")
	// ErrShareTargetChanged means the file changed while its link was created.
	ErrShareTargetChanged = errors.New("shared file changed while the link was created")
	// ErrShareTooLarge is returned when a recipient upload exceeds the size limit.
	ErrShareTooLarge = errors.New("share upload exceeds size limit")
)

// ShareService manages file and folder share links.
type ShareService interface {
	// Create shares an existing file or directory and returns the new share.
	Create(ctx context.Context, username string, path string, settings ShareSettings, expiresAt time.Time) (*model.Share, error)
	// List returns the user's active (non-revoked, non-expired) shares, newest first.
	List(username string) ([]model.Share, error)
	// Update changes the permissions and upload limit on one of the user's folder shares.
	Update(username string, id string, settings ShareUpdateSettings) (*model.Share, error)
	// Revoke permanently disables one of the user's shares by ID. It never
	// deletes the shared file, even when the share would delete it on expiry.
	Revoke(username string, id string) error
	// StartExpiryCleanup deletes the files of expired delete-on-expiry shares
	// now and then periodically until ctx ends.
	StartExpiryCleanup(ctx context.Context)
	// StopExpiryCleanup waits, until ctx ends, for the cleanup to return after
	// its own context ends, so shutdown does not interrupt a file being removed.
	StopExpiryCleanup(ctx context.Context) error
	// ResolveForRecipient returns the share for a token, or ErrShareNotFound for
	// unknown, expired, or revoked tokens.
	ResolveForRecipient(token string) (*model.Share, error)
	// OpenForRecipient opens the shared file for reading after re-validating the
	// target against the live mount list.
	OpenForRecipient(ctx context.Context, token string) (File, *model.FileInfo, error)
	// InfoForRecipient returns metadata for either a shared file or folder.
	InfoForRecipient(ctx context.Context, token string) (*model.FileInfo, string, error)
	// ListForRecipient returns entries below a shared folder. relativePath is
	// always relative to the folder root.
	ListForRecipient(ctx context.Context, token string, relativePath string) (*model.ShareDirectoryResponse, error)
	// OpenForRecipientPath opens a file below a shared folder.
	OpenForRecipientPath(ctx context.Context, token string, relativePath string) (File, *model.FileInfo, error)
	// WriteForRecipientPath creates or replaces a file below a writable shared
	// folder and returns the number of bytes written and its name.
	WriteForRecipientPath(ctx context.Context, token string, relativePath string, body io.Reader) (int64, string, error)
	// DeleteForRecipientPath removes a file or subfolder below a deletable share.
	DeleteForRecipientPath(ctx context.Context, token string, relativePath string) error
	// CreateFolderForRecipient creates a folder (and any missing parents) below a
	// full-access share.
	CreateFolderForRecipient(ctx context.Context, token string, relativePath string) error
	// PrepareDirectoryArchive validates a recipient folder and prepares its ZIP archive.
	PrepareDirectoryArchive(ctx context.Context, token string, relativePath string) (*DirectoryArchive, error)
}

// ShareSettings contains the recipient capabilities and per-link upload limit.
// DeleteOnExpiry deletes a shared file when the link expires.
type ShareSettings struct {
	Permissions    model.SharePermissions
	MaxUploadBytes int64
	DeleteOnExpiry bool
}

// ShareUpdateSettings distinguishes an omitted upload limit from an explicit one.
type ShareUpdateSettings struct {
	Permissions    model.SharePermissions
	MaxUploadBytes *int64
}

// ShareServiceConfig holds configuration for the share service.
// Mounts supplies the live mount list at access time so shares whose mount was
// removed, renamed, or flipped read-only after creation are re-validated.
type ShareServiceConfig struct {
	DataDir        string
	MaxUploadBytes int64
	Mounts         func() []model.MountPoint
	// Files returns an account's view of user files. Shares read and write as
	// their creator, so a link never grants more than the creator's identity.
	// Nil means every account uses the store's filesystem.
	Files func(account string) (filesystem.FS, error)
	// ArchiveTemps are the compress jobs' unfinished archives, which folder downloads leave out.
	ArchiveTemps *ArchiveTemps
	// Authorizer enforces per-user folder grants on share link creation and recipient access.
	Authorizer Authorizer
	// Changes hears of what recipients and expiry write, for the catalog.
	Changes FileChanges
}

type shareService struct {
	// store holds the share list; it is never used for user files.
	store          filesystem.FS
	files          func(account string) (filesystem.FS, error)
	archiveTemps   *ArchiveTemps
	authz          Authorizer
	changes        FileChanges
	mountList      func() []model.MountPoint
	filePath       string
	maxUploadBytes int64
	storageErr     error
	mu             sync.RWMutex
	cleanup        sync.WaitGroup
	// cleanupGate guards cleanupStopped, which keeps new cleanup changes from
	// starting once shutdown stops waiting; cleanupChanges counts changes in
	// progress, which shutdown always waits for.
	cleanupGate    sync.Mutex
	cleanupStopped bool
	cleanupChanges sync.WaitGroup
	// readMounts reads the host's mount table for expiry cleanup.
	readMounts func() ([]hostMount, error)
	// expiry is the file view that delete-on-expiry checks and deletes
	// through. It is nil when each account has its own files (NAS mode), so
	// the feature is off there: the cleanup cannot act as the share's creator.
	expiry *shareFiles
}

// shareRecord is the persistence shape for a share. It is separate from
// model.Share so internal routing fields stay out of any marshaled API response.
type shareRecord struct {
	ID             string                 `json:"id"`
	Token          string                 `json:"token"`
	MountName      string                 `json:"mountName"`
	RelPath        string                 `json:"relPath"`
	IsFolder       bool                   `json:"isFolder"`
	Permissions    model.SharePermissions `json:"permissions"`
	MaxUploadBytes int64                  `json:"maxUploadBytes,omitempty"`
	LegacyReplace  bool                   `json:"legacyReplace,omitempty"`
	FileName       string                 `json:"fileName"`
	CreatedAt      time.Time              `json:"createdAt"`
	ExpiresAt      time.Time              `json:"expiresAt,omitempty"`
	Revoked        bool                   `json:"revoked"`
	// RevokedAt is zero for links revoked before it was recorded.
	RevokedAt time.Time `json:"revokedAt,omitzero"`
	CreatedBy string    `json:"createdBy"`
	// Stores written before delete-on-expiry decode as nil, which keeps the file.
	DeleteOnExpiry *model.ShareFileIdentity `json:"deleteOnExpiry,omitempty"`
}

type sharesData struct {
	Shares []shareRecord `json:"shares"`
}

func NewShareService(fsys filesystem.FS, cfg ShareServiceConfig) ShareService {
	dataDir := cfg.DataDir
	if dataDir == "" {
		dataDir = config.DefaultDataDir
	}
	maxUploadBytes := cfg.MaxUploadBytes
	if maxUploadBytes <= 0 {
		maxUploadBytes = int64(config.DefaultMaxUploadMB) * 1024 * 1024
	}
	mountList := cfg.Mounts
	if mountList == nil {
		mountList = func() []model.MountPoint { return nil }
	}
	files := cfg.Files
	if files == nil {
		files = func(string) (filesystem.FS, error) { return fsys, nil }
	}
	shareSvc := &shareService{
		store:          fsys,
		files:          files,
		changes:        cfg.Changes,
		archiveTemps:   cfg.ArchiveTemps,
		authz:          cfg.Authorizer,
		mountList:      mountList,
		filePath:       filepath.Join(dataDir, config.SharesFileName),
		maxUploadBytes: maxUploadBytes,
		readMounts:     readHostMounts,
	}
	if cfg.Files == nil {
		shareSvc.expiry = &shareFiles{fs: fsys, mounts: newMounts(fsys, mountList)}
	}
	shareSvc.storageErr = shareSvc.secureExistingStore()
	return shareSvc
}

func (s *shareService) Create(ctx context.Context, username string, path string, settings ShareSettings, expiresAt time.Time) (*model.Share, error) {
	if s.storageErr != nil {
		return nil, s.storageErr
	}
	if username == "" {
		return nil, ErrInvalidOperation
	}
	files, err := s.files(username)
	if err != nil {
		return nil, err
	}
	creator := &shareFiles{fs: files, mounts: newMounts(files, s.mountList)}
	maxUploadBytes, err := s.resolveUploadLimit(settings.MaxUploadBytes)
	if err != nil {
		return nil, err
	}
	mount, fsPath, err := creator.mounts.resolve(path, readExisting)
	if err != nil {
		return nil, err
	}
	if s.authz != nil {
		if err := s.authz.CheckPath(ctx, username, path, fsPath, ActionView); err != nil {
			return nil, err
		}
		if settings.Permissions.Upload {
			if err := s.authz.CheckPath(ctx, username, path, fsPath, ActionUpload); err != nil {
				return nil, err
			}
		}
		if settings.Permissions.Delete || settings.DeleteOnExpiry {
			if err := s.authz.CheckPath(ctx, username, path, fsPath, ActionDelete); err != nil {
				return nil, err
			}
		}
		if settings.Permissions.Manage {
			if err := s.authz.CheckPath(ctx, username, path, fsPath, ActionManage); err != nil {
				return nil, err
			}
		}
	}
	info, err := creator.statTarget(fsPath)
	if err != nil {
		return nil, err
	}
	isFolder := info.IsDir()
	permissions := settings.Permissions
	if !isFolder && !info.Mode().IsRegular() {
		return nil, ErrNotFile
	}
	if isFolder {
		if permissions.Delete && !permissions.Upload {
			return nil, ErrInvalidOperation
		}
		if permissions.Manage && (!permissions.Upload || !permissions.Delete) {
			return nil, ErrInvalidOperation
		}
		permissions.View = true
		permissions.Download = true
		if !permissions.Upload {
			permissions.Delete = false
			permissions.LegacyReplace = false
		}
	} else {
		// A file link always includes the complete file experience. There is no
		// useful standalone "edit" mode for a single file share.
		permissions = model.SharePermissions{View: true, Download: true}
	}
	if permissions.Upload || permissions.Delete {
		if mount.ReadOnly {
			return nil, ErrPermissionDenied
		}
		if err := creator.mounts.requireWritablePath(fsPath, false); err != nil {
			return nil, err
		}
	}
	var deleteOnExpiry *model.ShareFileIdentity
	var deleteEntry string
	if settings.DeleteOnExpiry {
		if isFolder || !expiresAt.After(time.Now()) || s.expiry == nil {
			return nil, ErrInvalidOperation
		}
		deleteOnExpiry, deleteEntry, err = s.identifyDeletableFile(path, mount, fsPath)
		if err != nil {
			return nil, err
		}
	}
	mountRoot, err := creator.fs.EvalSymlinks(mount.Path)
	if err != nil {
		return nil, err
	}
	relPath, err := filepath.Rel(mountRoot, fsPath)
	if err != nil {
		return nil, err
	}
	if relPath == "." {
		relPath = ""
	}

	token, err := generateShareToken()
	if err != nil {
		return nil, err
	}
	share := model.Share{
		ID:             uuid.New().String(),
		Token:          token,
		MountName:      mount.Name,
		RelPath:        relPath,
		IsFolder:       isFolder,
		Permissions:    permissions,
		MaxUploadBytes: maxUploadBytes,
		FileName:       info.Name(),
		CreatedAt:      time.Now().UTC(),
		ExpiresAt:      expiresAt,
		CreatedBy:      username,
		DeleteOnExpiry: deleteOnExpiry,
	}

	s.mu.Lock()
	defer s.mu.Unlock()
	// The expiry pass holds the lock while it deletes, so a target checked
	// above may be gone now. Check again before handing out a link to it.
	if _, err := creator.statTarget(fsPath); err != nil {
		return nil, err
	}
	// A save may have replaced the file since its identity was recorded. That
	// file was not the one the owner chose to delete, so ask for a retry. Only
	// the file itself is checked here, so a slow mount elsewhere cannot hold
	// the lock.
	if deleteOnExpiry != nil {
		if err := s.stillIdentifies(deleteEntry, *deleteOnExpiry); err != nil {
			return nil, err
		}
	}
	data := s.loadLocked()
	data.Shares = append(data.Shares, toShareRecord(share))
	if err := s.saveLocked(data); err != nil {
		return nil, err
	}
	return &share, nil
}

func (s *shareService) resolveUploadLimit(requested int64) (int64, error) {
	if requested < 0 || requested > s.maxUploadBytes {
		return 0, ErrInvalidOperation
	}
	if requested == 0 {
		return s.maxUploadBytes, nil
	}
	return requested, nil
}

func (s *shareService) List(username string) ([]model.Share, error) {
	if s.storageErr != nil {
		return nil, s.storageErr
	}
	if username == "" {
		return nil, ErrInvalidOperation
	}

	s.mu.RLock()
	defer s.mu.RUnlock()

	data := s.loadLocked()
	now := time.Now()
	shares := make([]model.Share, 0, len(data.Shares))
	for _, record := range data.Shares {
		if record.CreatedBy != username || record.Revoked || isExpired(record.ExpiresAt, now) {
			continue
		}
		shares = append(shares, s.shareFromRecord(record))
	}
	sort.Slice(shares, func(i, j int) bool { return shares[i].CreatedAt.After(shares[j].CreatedAt) })
	return shares, nil
}

func (s *shareService) Revoke(username string, id string) error {
	if s.storageErr != nil {
		return s.storageErr
	}
	if username == "" {
		return ErrInvalidOperation
	}

	s.mu.Lock()
	defer s.mu.Unlock()

	data := s.loadLocked()
	for i := range data.Shares {
		if data.Shares[i].ID == id && data.Shares[i].CreatedBy == username {
			if !data.Shares[i].Revoked {
				data.Shares[i].Revoked = true
				data.Shares[i].RevokedAt = time.Now().UTC()
			}
			data.Shares[i].DeleteOnExpiry = nil
			return s.saveLocked(data)
		}
	}
	return ErrShareNotFound
}

func (s *shareService) Update(username string, id string, settings ShareUpdateSettings) (*model.Share, error) {
	if s.storageErr != nil {
		return nil, s.storageErr
	}
	if username == "" {
		return nil, ErrInvalidOperation
	}
	requestedPermissions := settings.Permissions
	if !requestedPermissions.View && !requestedPermissions.Download && !requestedPermissions.Upload && !requestedPermissions.Delete {
		return nil, ErrInvalidOperation
	}
	if requestedPermissions.Delete && !requestedPermissions.Upload {
		return nil, ErrInvalidOperation
	}
	if requestedPermissions.Manage && (!requestedPermissions.Upload || !requestedPermissions.Delete) {
		return nil, ErrInvalidOperation
	}
	permissions := model.SharePermissions{
		View:          true,
		Download:      true,
		Upload:        requestedPermissions.Upload,
		Delete:        requestedPermissions.Delete,
		Manage:        requestedPermissions.Manage,
		LegacyReplace: requestedPermissions.LegacyReplace && requestedPermissions.Upload && !requestedPermissions.Delete,
	}

	s.mu.Lock()
	defer s.mu.Unlock()

	data := s.loadLocked()
	for i := range data.Shares {
		record := &data.Shares[i]
		if record.ID != id {
			continue
		}
		if record.CreatedBy != username || record.Revoked || isExpired(record.ExpiresAt, time.Now()) || !record.IsFolder {
			return nil, ErrShareNotFound
		}
		share := s.shareFromRecord(*record)
		creator, err := s.creatorFiles(&share)
		if err != nil {
			return nil, err
		}
		mount, fsPath, err := creator.resolveShareTarget(&share)
		if err != nil {
			return nil, err
		}
		if permissions.Upload {
			if err := creator.checkCreatorAccess(context.Background(), &share, "", fsPath, ActionUpload); err != nil {
				return nil, ErrPermissionDenied
			}
		}
		if permissions.Delete {
			if err := creator.checkCreatorAccess(context.Background(), &share, "", fsPath, ActionDelete); err != nil {
				return nil, ErrPermissionDenied
			}
		}
		if permissions.Manage {
			if err := creator.checkCreatorAccess(context.Background(), &share, "", fsPath, ActionManage); err != nil {
				return nil, ErrPermissionDenied
			}
		}
		if permissions.Upload || permissions.Delete {
			if mount.ReadOnly {
				return nil, ErrPermissionDenied
			}
			if err := creator.mounts.requireWritablePath(fsPath, false); err != nil {
				return nil, err
			}
		}
		maxUploadBytes := share.MaxUploadBytes
		if settings.MaxUploadBytes != nil {
			maxUploadBytes, err = s.resolveUploadLimit(*settings.MaxUploadBytes)
			if err != nil {
				return nil, err
			}
		}
		share.Permissions = permissions
		share.MaxUploadBytes = maxUploadBytes
		data.Shares[i] = toShareRecord(share)
		if err := s.saveLocked(data); err != nil {
			return nil, err
		}
		return &share, nil
	}
	return nil, ErrShareNotFound
}

func (s *shareService) ResolveForRecipient(token string) (*model.Share, error) {
	if s.storageErr != nil {
		return nil, s.storageErr
	}

	s.mu.RLock()
	defer s.mu.RUnlock()

	return s.resolveActiveShareLocked(token, time.Now())
}

func (s *shareService) resolveActiveShareLocked(token string, now time.Time) (*model.Share, error) {
	for _, record := range s.loadLocked().Shares {
		if record.Token != token {
			continue
		}
		if record.Revoked || isExpired(record.ExpiresAt, now) {
			return nil, ErrShareNotFound
		}
		share := s.shareFromRecord(record)
		return &share, nil
	}
	return nil, ErrShareNotFound
}

func (s *shareService) OpenForRecipient(ctx context.Context, token string) (File, *model.FileInfo, error) {
	share, err := s.ResolveForRecipient(token)
	if err != nil {
		return nil, nil, err
	}
	creator, err := s.creatorFiles(share)
	if err != nil {
		return nil, nil, err
	}

	mount, fsPath, err := creator.resolveShareTarget(share)
	if err != nil {
		return nil, nil, err
	}
	info, err := creator.statTarget(fsPath)
	if err != nil {
		return nil, nil, err
	}
	if !info.Mode().IsRegular() {
		return nil, nil, ErrNotFile
	}
	file, err := creator.fs.Open(fsPath)
	if err != nil {
		return nil, nil, err
	}
	if err := errors.Join(verifyOpenFileWithinMount(creator.fs, mount, file), s.archiveTemps.refuseOpen(file, fsPath)); err != nil {
		_ = file.Close()
		return nil, nil, err
	}

	fileInfo := fileutil.ToFileInfo(info.Name(), share.MountName+"/"+share.RelPath, info)
	return file, &fileInfo, nil
}

func (s *shareService) InfoForRecipient(ctx context.Context, token string) (*model.FileInfo, string, error) {
	share, err := s.ResolveForRecipient(token)
	if err != nil {
		return nil, "", err
	}
	creator, err := s.creatorFiles(share)
	if err != nil {
		return nil, "", err
	}
	_, fsPath, err := creator.resolveShareTarget(share)
	if err != nil {
		return nil, "", err
	}
	info, err := creator.statTarget(fsPath)
	if err != nil {
		return nil, "", err
	}
	if share.IsFolder && !info.IsDir() {
		return nil, "", ErrNotDirectory
	}
	if !share.IsFolder && !info.Mode().IsRegular() {
		return nil, "", ErrNotFile
	}
	result := fileutil.ToFileInfo(info.Name(), share.MountName+"/"+share.RelPath, info)
	if share.IsFolder {
		return &result, "inode/directory", nil
	}
	return &result, fileutil.DetectMimeType(info.Name()), nil
}

func (s *shareService) ListForRecipient(ctx context.Context, token string, relativePath string) (*model.ShareDirectoryResponse, error) {
	share, err := s.ResolveForRecipient(token)
	if err != nil {
		return nil, err
	}
	creator, err := s.creatorFiles(share)
	if err != nil {
		return nil, err
	}
	if !share.Permissions.View {
		return nil, ErrPermissionDenied
	}
	_, target, _, err := creator.resolveFolderPath(share, relativePath, false)
	if err != nil {
		return nil, err
	}
	info, err := creator.statTarget(target)
	if err != nil {
		return nil, err
	}
	if !info.IsDir() {
		return nil, ErrNotDirectory
	}

	const maxShareEntries = 10_000
	entries, truncated, err := creator.fs.ReadDirLimit(target, maxShareEntries)
	if err != nil {
		return nil, err
	}
	if truncated {
		return nil, ErrDirectoryTooLarge
	}

	cleanPath, err := cleanShareRelativePath(relativePath)
	if err != nil {
		return nil, err
	}
	items := make([]model.ShareItem, 0, len(entries))
	for _, entry := range entries {
		if entry.Name() == model.TrashStorageDirName {
			continue
		}
		itemPath := filepath.ToSlash(filepath.Join(cleanPath, entry.Name()))
		_, resolvedEntry, _, resolveErr := creator.resolveFolderPath(share, itemPath, false)
		if resolveErr != nil {
			// Do not expose broken links or entries that escape the shared root.
			continue
		}
		entryInfo, statErr := creator.statTarget(resolvedEntry)
		if statErr != nil || (!entryInfo.IsDir() && !entryInfo.Mode().IsRegular()) {
			continue
		}
		item := model.ShareItem{
			Name:    entryInfo.Name(),
			Path:    itemPath,
			Size:    entryInfo.Size(),
			IsDir:   entryInfo.IsDir(),
			ModTime: entryInfo.ModTime(),
		}
		if !entryInfo.IsDir() {
			item.MimeType = fileutil.DetectMimeType(entryInfo.Name())
		}
		items = append(items, item)
	}

	sort.SliceStable(items, func(i, j int) bool {
		if items[i].IsDir != items[j].IsDir {
			return items[i].IsDir
		}
		if !items[i].ModTime.Equal(items[j].ModTime) {
			return items[i].ModTime.After(items[j].ModTime)
		}
		return fileutil.CompareNames(items[i].Name, items[j].Name) < 0
	})
	return &model.ShareDirectoryResponse{Path: cleanPath, Items: items}, nil
}

func (s *shareService) PrepareDirectoryArchive(ctx context.Context, token string, relativePath string) (*DirectoryArchive, error) {
	share, err := s.ResolveForRecipient(token)
	if err != nil {
		return nil, err
	}
	creator, err := s.creatorFiles(share)
	if err != nil {
		return nil, err
	}
	if !share.Permissions.Download {
		return nil, ErrPermissionDenied
	}
	_, target, root, err := creator.resolveFolderPath(share, relativePath, false)
	if err != nil {
		return nil, err
	}
	return prepareDirectoryArchive(ctx, creator.fs, target, root, s.archiveTemps)
}

func (s *shareService) OpenForRecipientPath(ctx context.Context, token string, relativePath string) (File, *model.FileInfo, error) {
	share, err := s.ResolveForRecipient(token)
	if err != nil {
		return nil, nil, err
	}
	creator, err := s.creatorFiles(share)
	if err != nil {
		return nil, nil, err
	}
	_, target, _, err := creator.resolveFolderPath(share, relativePath, false)
	if err != nil {
		return nil, nil, err
	}
	info, err := creator.statTarget(target)
	if err != nil {
		return nil, nil, err
	}
	if !info.Mode().IsRegular() {
		return nil, nil, ErrNotFile
	}
	file, err := creator.fs.Open(target)
	if err != nil {
		return nil, nil, err
	}
	mount, _, err := creator.resolveShareTarget(share)
	if err != nil {
		_ = file.Close()
		return nil, nil, err
	}
	if err := errors.Join(verifyOpenFileWithinMount(creator.fs, mount, file), s.archiveTemps.refuseOpen(file, target)); err != nil {
		_ = file.Close()
		return nil, nil, err
	}
	cleanPath, err := cleanShareRelativePath(relativePath)
	if err != nil {
		_ = file.Close()
		return nil, nil, err
	}
	fileInfo := fileutil.ToFileInfo(info.Name(), cleanPath, info)
	return file, &fileInfo, nil
}

func (s *shareService) WriteForRecipientPath(ctx context.Context, token string, relativePath string, body io.Reader) (int64, string, error) {
	share, err := s.ResolveForRecipient(token)
	if err != nil {
		return 0, "", err
	}
	creator, err := s.creatorFiles(share)
	if err != nil {
		return 0, "", err
	}
	if !share.IsFolder || !share.Permissions.Upload {
		return 0, "", ErrPermissionDenied
	}
	if err := ctx.Err(); err != nil {
		return 0, "", err
	}

	mount, target, _, err := creator.resolveFolderPath(share, relativePath, true)
	if err != nil {
		return 0, "", err
	}
	cleanRel, err := cleanShareRelativePath(relativePath)
	if err != nil {
		return 0, "", err
	}
	if err := creator.checkCreatorAccess(ctx, share, cleanRel, target, ActionUpload); err != nil {
		return 0, "", ErrPermissionDenied
	}
	if mount.ReadOnly {
		return 0, "", ErrPermissionDenied
	}
	if err := creator.mounts.requireWritablePath(target, false); err != nil {
		return 0, "", err
	}
	canReplace := share.Permissions.Delete || share.Permissions.LegacyReplace
	replacementMode := os.FileMode(0o644)
	exists, existsErr := creator.fs.Exists(target)
	if existsErr != nil {
		return 0, "", existsErr
	} else if exists {
		if !canReplace {
			return 0, "", ErrPermissionDenied
		}
		if err := creator.checkCreatorAccess(ctx, share, cleanRel, target, ActionEdit); err != nil {
			return 0, "", ErrPermissionDenied
		}
		if share.Permissions.Delete {
			if err := creator.checkCreatorAccess(ctx, share, cleanRel, target, ActionDelete); err != nil {
				return 0, "", ErrPermissionDenied
			}
		}
		info, statErr := creator.fs.Stat(target)
		if statErr != nil {
			return 0, "", statErr
		}
		if info.IsDir() || !info.Mode().IsRegular() {
			return 0, "", ErrNotFile
		}
		replacementMode = info.Mode().Perm()
	}
	parentInfo, err := creator.statTarget(filepath.Dir(target))
	if err != nil {
		return 0, "", err
	}
	if !parentInfo.IsDir() {
		return 0, "", ErrNotDirectory
	}

	temporary := target + ".share." + uuid.New().String()
	file, err := creator.fs.OpenFile(temporary, os.O_WRONLY|os.O_CREATE|os.O_EXCL, replacementMode)
	if err != nil {
		return 0, "", err
	}
	if err := creator.fs.Chmod(temporary, replacementMode); err != nil {
		_ = file.Close()
		_ = creator.fs.Remove(temporary)
		return 0, "", err
	}
	complete := false
	defer func() {
		_ = file.Close()
		if !complete {
			_ = creator.fs.Remove(temporary)
		}
	}()

	written, copyErr := io.Copy(file, io.LimitReader(body, share.MaxUploadBytes+1))
	if copyErr != nil {
		return 0, "", copyErr
	}
	// An empty upload is rejected so a failed upload cannot wipe a file. Full
	// access links edit files, and an edit may leave one empty.
	if written == 0 && !(exists && share.Permissions.Manage) {
		return 0, "", ErrInvalidOperation
	}
	if written > share.MaxUploadBytes {
		return 0, "", ErrShareTooLarge
	}
	if err := file.Sync(); err != nil {
		return 0, "", err
	}
	if err := file.Close(); err != nil {
		return 0, "", err
	}

	s.mu.Lock()
	defer s.mu.Unlock()
	share, err = s.resolveActiveShareLocked(token, time.Now())
	if err != nil {
		return 0, "", err
	}
	if !share.IsFolder || !share.Permissions.Upload {
		return 0, "", ErrPermissionDenied
	}
	canReplace = share.Permissions.Delete || share.Permissions.LegacyReplace
	if written == 0 && !share.Permissions.Manage {
		return 0, "", ErrPermissionDenied
	}
	if written > share.MaxUploadBytes {
		return 0, "", ErrShareTooLarge
	}
	finalMount, finalPath, _, err := creator.resolveFolderPath(share, relativePath, true)
	if err != nil {
		return 0, "", err
	}
	if err := creator.checkCreatorAccess(ctx, share, cleanRel, finalPath, ActionUpload); err != nil {
		return 0, "", ErrPermissionDenied
	}
	if written == 0 && share.Permissions.Manage {
		if err := creator.checkCreatorAccess(ctx, share, cleanRel, finalPath, ActionManage); err != nil {
			return 0, "", ErrPermissionDenied
		}
	}
	if err := creator.mounts.requireWritablePath(finalPath, false); err != nil {
		return 0, "", err
	}
	if finalMount.ReadOnly || finalPath != target {
		return 0, "", ErrPermissionDenied
	}
	if exists, existsErr := creator.fs.Exists(finalPath); existsErr != nil {
		return 0, "", existsErr
	} else if exists {
		if !canReplace {
			return 0, "", ErrPermissionDenied
		}
		if err := creator.checkCreatorAccess(ctx, share, cleanRel, finalPath, ActionEdit); err != nil {
			return 0, "", ErrPermissionDenied
		}
		if share.Permissions.Delete {
			if err := creator.checkCreatorAccess(ctx, share, cleanRel, finalPath, ActionDelete); err != nil {
				return 0, "", ErrPermissionDenied
			}
		}
		finalInfo, statErr := creator.fs.Stat(finalPath)
		if statErr != nil {
			return 0, "", statErr
		}
		if finalInfo.IsDir() || !finalInfo.Mode().IsRegular() {
			return 0, "", ErrNotFile
		}
		if err := creator.fs.Chmod(temporary, finalInfo.Mode().Perm()); err != nil {
			return 0, "", err
		}
	}
	if canReplace {
		err = creator.fs.Rename(temporary, finalPath)
	} else {
		err = creator.fs.RenameNoReplace(temporary, finalPath)
		if errors.Is(err, fs.ErrExist) {
			return 0, "", ErrPermissionDenied
		}
	}
	if err != nil {
		return 0, "", err
	}
	complete = true
	s.changed(share, cleanRel)
	return written, filepath.Base(finalPath), nil
}

// changed tells the catalog what changed below a shared folder.
func (s *shareService) changed(share *model.Share, rel string) {
	if s.changes != nil {
		s.changes.Changed(path.Join(share.MountName, filepath.ToSlash(share.RelPath), rel))
	}
}

func (s *shareService) afterWrite(err error, share *model.Share, rel string) error {
	if err == nil {
		s.changed(share, rel)
	}
	return err
}

func (s *shareService) CreateFolderForRecipient(ctx context.Context, token string, relativePath string) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	s.mu.RLock()
	defer s.mu.RUnlock()

	share, err := s.resolveActiveShareLocked(token, time.Now())
	if err != nil {
		return err
	}
	creator, err := s.creatorFiles(share)
	if err != nil {
		return err
	}
	if !share.IsFolder || !share.Permissions.Manage {
		return ErrPermissionDenied
	}
	cleanPath, err := cleanShareRelativePath(relativePath)
	if err != nil {
		return err
	}
	if cleanPath == "" {
		return ErrInvalidOperation
	}
	// allowMissing resolves symlinks in the existing part of the path and keeps the
	// result inside both the mount and the shared folder.
	mount, target, root, err := creator.resolveFolderPath(share, cleanPath, true)
	if err != nil {
		return err
	}
	if err := creator.checkCreatorAccess(ctx, share, cleanPath, target, ActionManage); err != nil {
		return ErrPermissionDenied
	}
	if err := creator.checkCreatorAccess(ctx, share, cleanPath, target, ActionUpload); err != nil {
		return ErrPermissionDenied
	}
	if mount.ReadOnly || !pathWithinRoot(root, target) || target == root {
		return ErrPermissionDenied
	}
	if info, err := creator.fs.Lstat(target); err == nil && !info.IsDir() {
		return ErrPathExists
	}
	if err := creator.mounts.requireWritablePath(target, false); err != nil {
		return err
	}
	return s.afterWrite(creator.fs.MkdirAllWithin(root, filepath.FromSlash(cleanPath), 0o755), share, cleanPath)
}

func (s *shareService) DeleteForRecipientPath(ctx context.Context, token string, relativePath string) error {
	if err := ctx.Err(); err != nil {
		return err
	}
	s.mu.RLock()
	defer s.mu.RUnlock()

	share, err := s.resolveActiveShareLocked(token, time.Now())
	if err != nil {
		return err
	}
	creator, err := s.creatorFiles(share)
	if err != nil {
		return err
	}
	if !share.IsFolder || !share.Permissions.Delete {
		return ErrPermissionDenied
	}
	mount, target, root, err := creator.resolveFolderPath(share, relativePath, false)
	if err != nil {
		return err
	}
	cleanPath, err := cleanShareRelativePath(relativePath)
	if err != nil {
		return err
	}
	if err := creator.checkCreatorAccess(ctx, share, cleanPath, target, ActionDelete); err != nil {
		return ErrPermissionDenied
	}
	entryPath := filepath.Join(root, filepath.FromSlash(cleanPath))
	if mount.ReadOnly || cleanPath == "" || !pathWithinRoot(root, target) || !pathWithinRoot(root, entryPath) {
		return ErrPermissionDenied
	}
	if err := creator.mounts.requireWritablePath(target, true); err != nil {
		return err
	}
	components := strings.Split(cleanPath, "/")
	current := root
	for index, component := range components {
		current = filepath.Join(current, component)
		info, err := creator.fs.Lstat(current)
		if err != nil {
			return err
		}
		if info.Mode()&os.ModeSymlink != 0 {
			if index != len(components)-1 {
				return ErrPermissionDenied
			}
			return s.afterWrite(creator.fs.Remove(current), share, cleanPath)
		}
		if index < len(components)-1 && !info.IsDir() {
			return ErrNotDirectory
		}
		if index == len(components)-1 && !info.IsDir() && !info.Mode().IsRegular() {
			return ErrNotFile
		}
	}
	return s.afterWrite(creator.fs.RemoveAll(entryPath), share, cleanPath)
}

func (f *shareFiles) resolveFolderPath(share *model.Share, relativePath string, allowMissing bool) (*model.MountPoint, string, string, error) {
	if !share.IsFolder {
		return nil, "", "", ErrNotDirectory
	}
	mount, root, err := f.resolveShareTarget(share)
	if err != nil {
		return nil, "", "", err
	}
	rootInfo, err := f.statTarget(root)
	if err != nil {
		return nil, "", "", err
	}
	if !rootInfo.IsDir() {
		return nil, "", "", ErrNotDirectory
	}
	cleanPath, err := cleanShareRelativePath(relativePath)
	if err != nil {
		return nil, "", "", err
	}
	if cleanPath == "" {
		return mount, root, root, nil
	}
	candidate := filepath.Join(root, filepath.FromSlash(cleanPath))
	if allowMissing {
		resolved, resolveErr := resolveWritablePathWithinMount(f.fs, mount, candidate)
		if resolveErr != nil {
			return nil, "", "", resolveErr
		}
		if !pathWithinRoot(root, resolved) {
			return nil, "", "", ErrPermissionDenied
		}
		return mount, resolved, root, nil
	}
	resolved, resolveErr := resolveExistingPathWithinMount(f.fs, mount, candidate)
	if resolveErr != nil {
		return nil, "", "", resolveErr
	}
	if !pathWithinRoot(root, resolved) {
		return nil, "", "", ErrPermissionDenied
	}
	return mount, resolved, root, nil
}

func cleanShareRelativePath(relativePath string) (string, error) {
	if strings.ContainsRune(relativePath, 0) {
		return "", validator.ErrInvalidPath
	}
	normalized := strings.ReplaceAll(relativePath, "\\", "/")
	if strings.HasPrefix(normalized, "/") {
		return "", validator.ErrPathTraversal
	}
	cleaned := path.Clean(normalized)
	if cleaned == "." {
		return "", nil
	}
	if cleaned == ".." || strings.HasPrefix(cleaned, "../") {
		return "", validator.ErrPathTraversal
	}
	if IsTrashReservedPath(cleaned) {
		return "", ErrPathNotFound
	}
	return cleaned, nil
}

// shareFiles reaches user files as one account.
type shareFiles struct {
	fs     filesystem.FS
	mounts *mounts
	authz  Authorizer
}

// creatorFiles is file access as the share's creator. A creator who lost file
// access makes the link look missing, like any other unresolvable share.
func (s *shareService) creatorFiles(share *model.Share) (*shareFiles, error) {
	files, err := s.files(share.CreatedBy)
	if err != nil {
		if errors.Is(err, ErrNoFileAccess) || errors.Is(err, ErrPermissionDenied) {
			return nil, ErrShareNotFound
		}
		return nil, err
	}
	return &shareFiles{fs: files, mounts: newMounts(files, s.mountList), authz: s.authz}, nil
}

func shareVirtualTarget(share *model.Share, cleanRel string) string {
	base := share.MountName
	if share.RelPath != "" && share.RelPath != "." {
		base = base + "/" + filepath.ToSlash(share.RelPath)
	}
	if cleanRel != "" && cleanRel != "." {
		return base + "/" + cleanRel
	}
	return base
}

func (f *shareFiles) checkCreatorAccess(ctx context.Context, share *model.Share, cleanRel, fsPath string, action AccessAction) error {
	if f.authz == nil {
		return nil
	}
	return f.authz.CheckPath(ctx, share.CreatedBy, shareVirtualTarget(share, cleanRel), fsPath, action)
}

// resolveShareTarget re-resolves a share's mount-relative path against the live
// mount list. A mount that no longer exists makes the share unresolvable, which
// is reported as ErrShareNotFound so recipients see a uniform failure.
func (f *shareFiles) resolveShareTarget(share *model.Share) (*model.MountPoint, string, error) {
	virtual := share.MountName
	if share.RelPath != "" && share.RelPath != "." {
		virtual = share.MountName + "/" + share.RelPath
	}
	mount, fsPath, err := f.mounts.resolve(virtual, readExisting)
	if err != nil {
		if errors.Is(err, ErrMountPointNotFound) || errors.Is(err, ErrPathNotFound) || errors.Is(err, ErrPermissionDenied) {
			return nil, "", ErrShareNotFound
		}
		return nil, "", err
	}
	if f.authz != nil {
		if err := f.authz.CheckPath(context.Background(), share.CreatedBy, virtual, fsPath, ActionView); err != nil {
			return nil, "", ErrShareNotFound
		}
	}
	info, err := f.statTarget(fsPath)
	if err != nil {
		if errors.Is(err, ErrPathNotFound) {
			return nil, "", ErrShareNotFound
		}
		return nil, "", err
	}
	if (share.IsFolder && !info.IsDir()) || (!share.IsFolder && !info.Mode().IsRegular()) {
		return nil, "", ErrShareNotFound
	}
	return mount, fsPath, nil
}

// statTarget stats a resolved share target, mapping a missing file to
// ErrPathNotFound across both the OS and in-memory filesystems (whose Stat
// errors do not uniformly satisfy fs.ErrNotExist).
func (f *shareFiles) statTarget(fsPath string) (fs.FileInfo, error) {
	exists, err := f.fs.Exists(fsPath)
	if err != nil {
		return nil, err
	}
	if !exists {
		return nil, ErrPathNotFound
	}
	return f.fs.Stat(fsPath)
}

// secureExistingStore tightens storage created by earlier BoxBox versions
// before its bearer tokens can be served.
func (s *shareService) secureExistingStore() error {
	exists, err := s.store.Exists(s.filePath)
	if err != nil || !exists {
		return err
	}
	if err := s.store.Chmod(filepath.Dir(s.filePath), 0o700); err != nil {
		return err
	}
	return s.store.Chmod(s.filePath, 0o600)
}

// loadLocked reads the store, treating an unreadable or corrupt one as empty.
func (s *shareService) loadLocked() *sharesData {
	data, err := s.readStoreLocked()
	if err != nil {
		log.Warn().Err(err).Str("path", s.filePath).Msg("Could not load shares file, starting empty")
		return &sharesData{Shares: []shareRecord{}}
	}
	return data
}

// readStoreLocked reads the store and reports a read or decode error, for
// callers that must not mistake a failed read for a store without links.
func (s *shareService) readStoreLocked() (*sharesData, error) {
	data := &sharesData{Shares: []shareRecord{}}
	exists, err := s.store.Exists(s.filePath)
	if err != nil {
		return nil, err
	}
	if !exists {
		return data, nil
	}
	file, err := s.store.ReadFile(s.filePath)
	if err != nil {
		return nil, err
	}
	if len(file) == 0 {
		return data, nil
	}
	if err := json.Unmarshal(file, data); err != nil {
		return nil, err
	}
	return data, nil
}

func (s *shareService) saveLocked(data *sharesData) error {
	directory := filepath.Dir(s.filePath)
	if err := s.store.MkdirAll(directory, 0o700); err != nil {
		return err
	}
	if err := s.store.Chmod(directory, 0o700); err != nil {
		return err
	}
	fileData, err := json.MarshalIndent(data, "", "  ")
	if err != nil {
		return err
	}
	// Write to a temporary sibling, then rename so a crash mid-write can never
	// leave a half-written shares file behind.
	temporary := s.filePath + ".tmp." + uuid.New().String()
	if err := s.store.WriteFile(temporary, fileData, 0o600); err != nil {
		_ = s.store.Remove(temporary)
		return err
	}
	if err := s.store.Chmod(temporary, 0o600); err != nil {
		_ = s.store.Remove(temporary)
		return err
	}
	if err := s.store.Rename(temporary, s.filePath); err != nil {
		_ = s.store.Remove(temporary)
		return err
	}
	return s.store.Chmod(s.filePath, 0o600)
}

func generateShareToken() (string, error) {
	buf := make([]byte, 32)
	if _, err := rand.Read(buf); err != nil {
		return "", err
	}
	return base64.RawURLEncoding.EncodeToString(buf), nil
}

func isExpired(expiresAt time.Time, now time.Time) bool {
	return !expiresAt.IsZero() && !expiresAt.After(now)
}

func toShareRecord(share model.Share) shareRecord {
	return shareRecord{
		ID:             share.ID,
		Token:          share.Token,
		MountName:      share.MountName,
		RelPath:        share.RelPath,
		IsFolder:       share.IsFolder,
		Permissions:    share.Permissions,
		MaxUploadBytes: share.MaxUploadBytes,
		LegacyReplace:  share.Permissions.LegacyReplace,
		FileName:       share.FileName,
		CreatedAt:      share.CreatedAt,
		ExpiresAt:      share.ExpiresAt,
		Revoked:        share.Revoked,
		CreatedBy:      share.CreatedBy,
		DeleteOnExpiry: share.DeleteOnExpiry,
	}
}

func fromShareRecord(record shareRecord) model.Share {
	permissions := record.Permissions
	permissions.LegacyReplace = record.LegacyReplace || permissions.LegacyReplace
	if !permissions.Upload {
		permissions.Delete = false
		permissions.LegacyReplace = false
	}
	share := model.Share{
		ID:             record.ID,
		Token:          record.Token,
		MountName:      record.MountName,
		RelPath:        record.RelPath,
		IsFolder:       record.IsFolder,
		Permissions:    permissions,
		MaxUploadBytes: record.MaxUploadBytes,
		FileName:       record.FileName,
		CreatedAt:      record.CreatedAt,
		ExpiresAt:      record.ExpiresAt,
		Revoked:        record.Revoked,
		CreatedBy:      record.CreatedBy,
		DeleteOnExpiry: record.DeleteOnExpiry,
	}
	if !share.IsFolder {
		share.Permissions = model.SharePermissions{View: true, Download: true}
	} else {
		share.Permissions.View = true
		share.Permissions.Download = true
	}
	return share
}

func (s *shareService) shareFromRecord(record shareRecord) model.Share {
	share := fromShareRecord(record)
	if share.MaxUploadBytes <= 0 || share.MaxUploadBytes > s.maxUploadBytes {
		share.MaxUploadBytes = s.maxUploadBytes
	}
	return share
}
