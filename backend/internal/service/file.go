// Package service provides business logic for the file manager.
package service

import (
	"context"
	"errors"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"syscall"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

// File service errors
var (
	ErrPathNotFound     = errors.New("path not found")
	ErrPathExists       = errors.New("path already exists")
	ErrNotDirectory     = errors.New("path is not a directory")
	ErrNotFile          = errors.New("path is not a file")
	ErrPermissionDenied = errors.New("permission denied")
	// ErrNoFileAccess is returned in NAS mode for an account with no NAS identity.
	ErrNoFileAccess       = errors.New("account has no NAS identity")
	ErrInvalidOperation   = errors.New("invalid operation")
	ErrMountPointNotFound = errors.New("mount point not found")
	ErrDirectoryNotEmpty  = errors.New("directory is not empty")
	ErrDirectoryTooLarge  = errors.New("directory exceeds entry limit")
	// ErrModeRefused is the kernel refusing a mode change: the item is someone else's, or
	// immutable or append-only.
	ErrModeRefused = errors.New("the system refused to change the permissions")
	// ErrNotInItemGroup refuses a mode change the kernel would make while silently clearing
	// set-group-ID, as it does for a caller outside the item's group.
	ErrNotInItemGroup = errors.New("this account is not in the item's group, so changing its permissions would clear its shared-group bit")
	// ErrSharedGroupCleared is a mode change after which the kernel cleared set-group-ID
	// though ErrNotInItemGroup did not foresee it.
	ErrSharedGroupCleared = errors.New("this account is not in the item's group, so changing its permissions cleared its shared-group bit; the other permissions were put back")
	// ErrLinkMode refuses a mode change on a link, which has no permissions of its own.
	ErrLinkMode = errors.New("a link has no permissions of its own")
	// ErrModeUnsupported refuses a mode change on a server that does not offer them.
	ErrModeUnsupported = errors.New("permission changes are not supported on this server")
	// ErrReadOnlyFilesystem is a write to a file system the kernel holds read-only.
	ErrReadOnlyFilesystem = errors.New("the file system is read-only")
)

const defaultDirectoryEntryLimit = 10_000

// File represents an open file that can be read and seeked
type File interface {
	io.Reader
	io.Seeker
	io.Closer
}

// WriteFile represents an open file that can be written to
type WriteFile interface {
	io.Writer
	io.Closer
}

// DirectoryReader contains read-only directory operations.
type DirectoryReader interface {
	// List returns every entry of a directory
	List(ctx context.Context, path string) (*model.FileList, error)
	// Peek returns a few entries of a directory for its grid tile, pictures first
	Peek(ctx context.Context, path string, includeHidden bool) ([]model.FileInfo, error)
	// Properties returns owners and dates of items and totals with their folders walked
	Properties(ctx context.Context, paths []string) (*model.PropertiesResponse, error)
	// GetInfo returns metadata for a file or directory
	GetInfo(ctx context.Context, path string) (*model.FileInfo, error)
	// EntryInfo is GetInfo without following a final symlink
	EntryInfo(ctx context.Context, path string) (*model.FileInfo, error)
	// ListMountPoints returns all configured mount points
	ListMountPoints() []model.MountPoint
	// ListMountPointsForUser returns the mount points or granted folders visible to the authenticated user.
	ListMountPointsForUser(ctx context.Context) []model.MountPoint
	// GetDriveStats returns disk usage statistics for all mount points
	GetDriveStats(ctx context.Context) (*model.DriveStatsResponse, error)
}

// FileCommander contains mutating filesystem operations.
type FileCommander interface {
	WriteFile(ctx context.Context, path string, content []byte) error
	CreateDir(ctx context.Context, path string) error
	Rename(ctx context.Context, oldPath, newPath string) error
	Delete(ctx context.Context, path string) error
	RemoveEmptyDirectory(ctx context.Context, path string) error
	CreateFile(ctx context.Context, path string) (WriteFile, error)
	// SetMode gives an item the permission bits perm and returns the bits it now has.
	SetMode(ctx context.Context, path string, perm fs.FileMode) (fs.FileMode, error)
	// CreateLink makes a symlink in folder to target, at name or the first free numbered name
	CreateLink(ctx context.Context, folder, name, target string) (*model.FileInfo, error)
	// SetHidden lists an item in its folder's .hidden file, or takes it out, and returns the item
	SetHidden(ctx context.Context, path string, hidden bool) (*model.FileInfo, error)
	// RenameBatch checks a bulk rename and, when apply is set, renames every item or none
	RenameBatch(ctx context.Context, items []BatchRename, apply bool) ([]BatchRenameResult, error)
	// ContentTypes reads files' first bytes to find extensions that do not match
	ContentTypes(ctx context.Context, paths []string) ([]ContentCheck, error)
}

// FileStreamer contains streaming-oriented filesystem operations.
type FileStreamer interface {
	OpenFile(ctx context.Context, path string) (File, *model.FileInfo, error)
	PrepareDirectoryArchive(ctx context.Context, path string) (*DirectoryArchive, error)
	// ResolveForWrite confines a virtual path to a writable mount; the path may not exist yet
	ResolveForWrite(path string) (*model.MountPoint, string, error)
	// GetFilesystem returns the underlying filesystem for advanced operations
	GetFilesystem() filesystem.FS
}

type FileManager interface {
	DirectoryReader
	FileCommander
}

// FileService is the composed compatibility interface used during wiring.
type FileService interface {
	FileManager
	FileStreamer
}

// fileService implements FileService
type fileService struct {
	fs                  filesystem.FS
	mounts              *mounts
	authz               Authorizer
	directoryEntryLimit int
	// identity is whom the kernel checks file access against; nil where unknown.
	identity     *Identity
	archiveTemps *ArchiveTemps
}

// FileServiceConfig holds configuration for the file service
type FileServiceConfig struct {
	MountPoints []model.MountPoint
	// Mounts supplies a dynamic mount list; when non-nil it takes precedence over MountPoints.
	Mounts func() []model.MountPoint
	// Authorizer enforces per-user folder grants and direct shares when non-nil.
	Authorizer Authorizer
	// DirectoryEntryLimit uses the default 10,000-entry cap when zero; negative disables the cap.
	DirectoryEntryLimit int
	// Identity is the NAS worker's, which files are reached as; nil means this process's.
	Identity *Identity
	// ArchiveTemps are the compress jobs' unfinished archives, which folder downloads leave out.
	ArchiveTemps *ArchiveTemps
}

// NewFileService creates a new file service
func NewFileService(fsys filesystem.FS, cfg FileServiceConfig) FileService {
	directoryEntryLimit := cfg.DirectoryEntryLimit
	if directoryEntryLimit == 0 {
		directoryEntryLimit = defaultDirectoryEntryLimit
	}
	mountList := cfg.Mounts
	if mountList == nil {
		mountList = fixedMounts(cfg.MountPoints)
	}
	return &fileService{
		fs:                  fsys,
		mounts:              newMounts(fsys, mountList),
		authz:               cfg.Authorizer,
		directoryEntryLimit: directoryEntryLimit,
		identity:            actingIdentity(cfg.Identity),
		archiveTemps:        cfg.ArchiveTemps,
	}
}

func (s *fileService) resolveAuth(ctx context.Context, path string, access pathAccess, action AccessAction) (*model.MountPoint, string, error) {
	mount, fsPath, err := s.mounts.resolve(path, access)
	if err != nil {
		return nil, "", err
	}
	if s.authz != nil {
		if err := s.authz.CheckPath(ctx, authcontext.Username(ctx), path, fsPath, action); err != nil {
			return nil, "", err
		}
	}
	return mount, fsPath, nil
}

// ListMountPoints returns all configured mount points
func (s *fileService) ListMountPoints() []model.MountPoint {
	return s.mounts.list()
}

// ListMountPointsForUser returns only the roots or granted folders visible to the current user.
func (s *fileService) ListMountPointsForUser(ctx context.Context) []model.MountPoint {
	all := s.mounts.list()
	if s.authz == nil {
		return all
	}
	return s.authz.FilterMounts(authcontext.Username(ctx), all)
}

// GetDriveStats returns disk usage statistics for all mount points
// Mount points with auto_discover enabled are expanded to their discovered sub-mounts
func (s *fileService) GetDriveStats(ctx context.Context) (*model.DriveStatsResponse, error) {
	// Expand auto-discover mount points
	effectiveMounts := DiscoverMountPoints(s.fs, s.mounts.list())
	if s.authz != nil {
		effectiveMounts = s.authz.FilterMounts(authcontext.Username(ctx), effectiveMounts)
	}
	drives := make([]model.DriveStats, 0, len(effectiveMounts))

	for _, mount := range effectiveMounts {
		// Places are folder shortcuts, not storage; they are not drive cards.
		if mount.Kind == model.MountKindPlace {
			continue
		}
		stats, err := getDiskUsage(mount.Path)
		if err != nil {
			// Skip mounts we can't stat, but continue with others
			continue
		}

		drives = append(drives, model.DriveStats{
			Name:       mount.Name,
			Path:       mount.Path,
			Device:     stats.Device,
			FSType:     stats.FSType,
			MountPoint: stats.MountPoint,
			TotalBytes: stats.Total,
			FreeBytes:  stats.Free,
			UsedBytes:  stats.Used,
			UsedPct:    stats.UsedPct,
			ReadOnly:   mount.ReadOnly,
		})
	}

	return &model.DriveStatsResponse{Drives: drives}, nil
}

// diskUsage holds disk usage statistics
type diskUsage struct {
	Total      uint64
	Free       uint64
	Used       uint64
	UsedPct    float64
	Device     string // The underlying device (e.g., /dev/sda1)
	FSType     string // Filesystem type (e.g., ext4, ntfs)
	MountPoint string // Actual mount point in the system
}

// ResolveForWrite confines a virtual path to a writable mount; the path may not exist yet
func (s *fileService) ResolveForWrite(path string) (*model.MountPoint, string, error) {
	return s.mounts.resolve(path, writeMaybeMissing)
}

// ResolveForWriteContext confines a virtual path and enforces upload/write authorization for ctx's user.
func (s *fileService) ResolveForWriteContext(ctx context.Context, path string) (*model.MountPoint, string, error) {
	return s.resolveAuth(ctx, path, writeMaybeMissing, ActionUpload)
}

// List returns every entry of a directory, hidden ones included, in directory order, subject to
// the server entry limit. The client sorts and filters, so one read serves every view of the folder.
func (s *fileService) List(ctx context.Context, path string) (*model.FileList, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}

	// Resolve the path to filesystem path
	mount, fsPath, err := s.resolveAuth(ctx, path, readExisting, ActionView)
	if err != nil {
		return nil, err
	}

	// Check if path exists and is a directory
	info, err := s.fs.Stat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return nil, ErrPathNotFound
		}
		return nil, err
	}
	if !info.IsDir() {
		return nil, ErrNotDirectory
	}
	if err := ctx.Err(); err != nil {
		return nil, err
	}

	entries, truncated, err := s.fs.ReadDirFileInfoLimit(fsPath, s.directoryEntryLimit)
	if err != nil {
		return nil, err
	}
	if truncated {
		return nil, ErrDirectoryTooLarge
	}
	if err := ctx.Err(); err != nil {
		return nil, err
	}

	items := make([]model.FileInfo, 0, len(entries))
	modeStrings := make(map[fs.FileMode]string)
	parentPath := filepath.Clean(path)
	links := linkResolver{fs: s.fs, mount: mount}
	hasHiddenList := false
	for _, entry := range entries {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		if entry.Name() == model.TrashStorageDirName {
			continue
		}
		mode := entry.Mode()
		permissions, ok := modeStrings[mode]
		if !ok {
			permissions = mode.String()
			modeStrings[mode] = permissions
		}
		item := fileutil.ToFileInfoWithPermissions(
			entry.Name(),
			joinListingPath(parentPath, entry.Name()),
			entry,
			permissions,
		)
		if mode&fs.ModeSymlink != 0 {
			item.Link = links.target(joinListingPath(fsPath, entry.Name()))
		}
		hasHiddenList = hasHiddenList || (mode.IsRegular() && entry.Name() == filesystem.HiddenListName)
		items = append(items, item)
	}
	// Read only when the folder has one, so other listings cost nothing more.
	if hasHiddenList {
		markHidden(items, filesystem.HiddenNames(s.fs, fsPath))
	}

	return &model.FileList{
		Path:  path,
		Items: items,
	}, nil
}

func markHidden(items []model.FileInfo, listed map[string]struct{}) {
	if len(listed) == 0 {
		return
	}
	for index := range items {
		_, items[index].Hidden = listed[items[index].Name]
	}
}

// Peek returns up to three entries of a directory, pictures first and then by name,
// chosen from its first entries, as the desktop app draws a folder's contents in its tile.
func (s *fileService) Peek(ctx context.Context, path string, includeHidden bool) ([]model.FileInfo, error) {
	_, fsPath, err := s.resolveAuth(ctx, path, readExisting, ActionView)
	if err != nil {
		return nil, err
	}
	info, err := s.fs.Stat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return nil, ErrPathNotFound
		}
		return nil, err
	}
	if !info.IsDir() {
		return nil, ErrNotDirectory
	}
	infos, err := s.fs.ReadDirPreview(fsPath, includeHidden)
	if err != nil {
		return nil, err
	}
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	parentPath := filepath.Clean(path)
	items := make([]model.FileInfo, 0, len(infos))
	for _, info := range infos {
		if info.Name() == model.TrashStorageDirName {
			continue
		}
		items = append(items, fileutil.ToFileInfoWithPermissions(
			info.Name(), joinListingPath(parentPath, info.Name()), info, info.Mode().String(),
		))
	}
	return items, nil
}

const (
	// MaxPropertiesPaths bounds one Properties request.
	MaxPropertiesPaths = 1000
	// propertiesWalkEntries bounds the walk; past it, or past anything unreadable, the totals
	// are a lower bound.
	propertiesWalkEntries = 200_000
)

// Properties returns each item's owner, group and dates, where the platform tells them, and
// the files, folders and bytes the items hold, every folder walked, links not followed. A
// single item also gets its permissions.
func (s *fileService) Properties(ctx context.Context, paths []string) (*model.PropertiesResponse, error) {
	if len(paths) == 0 || len(paths) > MaxPropertiesPaths {
		return nil, ErrInvalidOperation
	}
	response := &model.PropertiesResponse{Items: make([]model.ItemProperties, 0, len(paths)), Complete: true}
	walker := NewWalker(s.fs)
	budget := propertiesWalkEntries
	exhausted := false
	for _, path := range paths {
		// The item itself, so a selected link is described, not its target.
		mount, fsPath, err := s.resolveAuth(ctx, path, readEntry, ActionView)
		if err != nil {
			return nil, err
		}
		info, err := s.fs.Lstat(fsPath)
		if err != nil {
			if errors.Is(err, fs.ErrNotExist) {
				return nil, ErrPathNotFound
			}
			return nil, err
		}
		props := model.ItemProperties{Path: path}
		ownership(info, &props)
		if len(paths) == 1 {
			props.Permissions = s.permissions(mount, path, fsPath, info)
		}
		response.Items = append(response.Items, props)
		if !info.IsDir() {
			response.Files++
			response.Bytes += info.Size()
			continue
		}
		response.Folders++
		if exhausted || budget <= 0 {
			response.Complete = false
			continue
		}
		visited := 0
		err = walker.Walk(ctx, fsPath, WalkOptions{
			IncludeHidden: true, SkipUnreadable: true, LoadMetadata: true, MaxEntries: budget, IncludeSymlinks: true,
			Skipped: func() { response.Complete = false },
		}, func(entry WalkEntry) error {
			visited++
			if entry.DirEntry.IsDir() {
				response.Folders++
			} else {
				response.Files++
				if entry.Metadata != nil && entry.Metadata.Mode().IsRegular() {
					response.Bytes += entry.Metadata.Size()
				}
			}
			return nil
		})
		budget -= visited
		if errors.Is(err, ErrDirectoryTooLarge) {
			exhausted = true
			response.Complete = false
		} else if err != nil {
			return nil, err
		}
	}
	return response, nil
}

// GetInfo returns metadata for a file or directory
func (s *fileService) GetInfo(ctx context.Context, path string) (*model.FileInfo, error) {
	// Resolve the path to filesystem path
	_, fsPath, err := s.resolveAuth(ctx, path, readExisting, ActionView)
	if err != nil {
		return nil, err
	}

	// Get file info
	info, err := s.fs.Stat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return nil, ErrPathNotFound
		}
		return nil, err
	}

	fileInfo := fileutil.ToFileInfo(info.Name(), path, info)
	return &fileInfo, nil
}

// EntryInfo describes the entry itself, so a symlink to a folder is not a folder.
func (s *fileService) EntryInfo(ctx context.Context, path string) (*model.FileInfo, error) {
	mount, fsPath, err := s.resolveAuth(ctx, path, readEntry, ActionView)
	if err != nil {
		return nil, err
	}
	info, err := s.fs.Lstat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return nil, ErrPathNotFound
		}
		return nil, err
	}

	fileInfo := fileutil.ToFileInfo(info.Name(), path, info)
	if info.Mode()&fs.ModeSymlink != 0 {
		links := linkResolver{fs: s.fs, mount: mount}
		fileInfo.Link = links.target(fsPath)
	}
	return &fileInfo, nil
}

// CreateDir creates a new directory
func (s *fileService) CreateDir(ctx context.Context, path string) error {
	// Resolve the path to filesystem path
	_, fsPath, err := s.resolveAuth(ctx, path, writeMaybeMissing, ActionEdit)
	if err != nil {
		return err
	}

	// Check if path already exists
	exists, err := s.fs.Exists(fsPath)
	if err != nil {
		return err
	}
	if exists {
		return ErrPathExists
	}

	// Create directory
	return s.fs.MkdirAll(fsPath, 0755)
}

// Rename renames/moves a file or directory
func (s *fileService) Rename(ctx context.Context, oldPath, newPath string) error {
	// Resolve old path; a symlink is renamed itself, not its target
	_, oldFsPath, err := s.resolveAuth(ctx, oldPath, writeEntry, ActionEdit)
	if err != nil {
		return err
	}

	if err := s.mounts.requireWritablePath(oldFsPath, true); err != nil {
		return err
	}

	// Resolve new path
	newMount, newFsPath, err := s.resolveAuth(ctx, newPath, writeMaybeMissing, ActionEdit)
	if err != nil {
		return err
	}

	if err := s.mounts.requireWritablePath(newFsPath, true); err != nil {
		return err
	}

	// Check if old path exists
	exists, err := s.fs.Exists(oldFsPath)
	if err != nil {
		return err
	}
	if !exists {
		return ErrPathNotFound
	}

	// Check if new path already exists
	exists, err = s.fs.Exists(newFsPath)
	if err != nil {
		return err
	}
	if exists {
		return ErrPathExists
	}

	// Perform rename
	if err := requireLinkWithinMountAt(s.fs, oldFsPath, newMount.Path, newFsPath); err != nil {
		return err
	}
	if err := s.fs.Rename(oldFsPath, newFsPath); err != nil {
		return err
	}
	// Checked again in place, in case the entry changed. Links inside a renamed
	// folder are not checked; see docs/api-files.md.
	if err := requireLinkWithinMountAt(s.fs, newFsPath, newMount.Path, newFsPath); err != nil {
		return errors.Join(err, s.fs.RenameNoReplace(newFsPath, oldFsPath))
	}
	return nil
}

// Delete removes a file or directory
func (s *fileService) Delete(ctx context.Context, path string) error {
	// Resolve the path to filesystem path; a symlink is removed itself, not its target
	_, fsPath, err := s.resolveAuth(ctx, path, writeEntry, ActionDelete)
	if err != nil {
		return err
	}

	if err := s.mounts.requireWritablePath(fsPath, true); err != nil {
		return err
	}

	// Check if path exists
	exists, err := s.fs.Exists(fsPath)
	if err != nil {
		return err
	}
	if !exists {
		return ErrPathNotFound
	}

	// Remove file or directory
	return s.fs.RemoveAll(fsPath)
}

// RemoveEmptyDirectory removes an emptied source folder after a move.
func (s *fileService) RemoveEmptyDirectory(ctx context.Context, path string) error {
	mount, fsPath, err := s.resolveAuth(ctx, path, writeEntry, ActionDelete)
	if err != nil {
		return err
	}
	if path == mount.Name {
		return ErrInvalidOperation
	}
	if err := s.mounts.requireWritablePath(fsPath, true); err != nil {
		return err
	}
	err = s.fs.RemoveEmptyDirectory(fsPath)
	switch {
	case errors.Is(err, fs.ErrNotExist):
		return ErrPathNotFound
	case errors.Is(err, syscall.ENOTDIR):
		return ErrNotDirectory
	case errors.Is(err, syscall.ENOTEMPTY), errors.Is(err, syscall.EEXIST):
		return ErrDirectoryNotEmpty
	default:
		return err
	}
}

// OpenFile opens a file for reading using the filesystem abstraction
func (s *fileService) OpenFile(ctx context.Context, path string) (File, *model.FileInfo, error) {
	// Resolve the path to filesystem path
	mount, fsPath, err := s.resolveAuth(ctx, path, readExisting, ActionDownload)
	if err != nil {
		return nil, nil, err
	}

	// Get file info
	info, err := s.fs.Stat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return nil, nil, ErrPathNotFound
		}
		return nil, nil, err
	}

	// Check if it's a directory
	if info.IsDir() {
		return nil, nil, ErrNotFile
	}

	// Open the file
	if !info.Mode().IsRegular() {
		return nil, nil, ErrNotFile
	}
	file, err := s.fs.Open(fsPath)
	if err != nil {
		return nil, nil, err
	}
	if err := errors.Join(verifyOpenFileWithinMount(s.fs, mount, file), s.archiveTemps.refuseOpen(file, fsPath)); err != nil {
		_ = file.Close()
		return nil, nil, err
	}

	fileInfo := fileutil.ToFileInfo(info.Name(), path, info)
	return file, &fileInfo, nil
}

func (s *fileService) PrepareDirectoryArchive(ctx context.Context, path string) (*DirectoryArchive, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	mount, fsPath, err := s.resolveAuth(ctx, path, readExisting, ActionDownload)
	if err != nil {
		return nil, err
	}
	return prepareDirectoryArchive(ctx, s.fs, fsPath, mount.Path, s.archiveTemps)
}

// CreateFile creates a new file for writing using the filesystem abstraction
func (s *fileService) CreateFile(ctx context.Context, path string) (WriteFile, error) {
	// Resolve the path to filesystem path
	_, fsPath, err := s.resolveAuth(ctx, path, writeMaybeMissing, ActionUpload)
	if err != nil {
		return nil, err
	}

	// New-file creation must not truncate an existing item.
	exists, err := s.fs.Exists(fsPath)
	if err != nil {
		return nil, err
	}
	if exists {
		return nil, ErrPathExists
	}

	// Ensure parent directory exists
	parentDir := filepath.Dir(fsPath)
	if err := s.fs.MkdirAll(parentDir, 0755); err != nil {
		return nil, err
	}

	// Create the file
	file, err := s.fs.OpenFile(fsPath, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0644)
	if err != nil {
		return nil, err
	}

	return file, nil
}

// WriteFile overwrites an existing file using the filesystem abstraction
func (s *fileService) WriteFile(ctx context.Context, path string, content []byte) error {
	// Resolve the path to filesystem path
	_, fsPath, err := s.resolveAuth(ctx, path, writeExisting, ActionEdit)
	if err != nil {
		return err
	}

	info, err := s.fs.Stat(fsPath)
	if err != nil {
		if errors.Is(err, fs.ErrNotExist) {
			return ErrPathNotFound
		}
		return err
	}
	if info.IsDir() {
		return ErrNotFile
	}
	return filesystem.ReplaceFile(s.fs, fsPath, content, info)
}

// GetFilesystem returns the underlying filesystem for advanced operations
func (s *fileService) GetFilesystem() filesystem.FS {
	return s.fs
}

func joinListingPath(parent, name string) string {
	if parent == "." {
		return name
	}
	if parent[len(parent)-1] == filepath.Separator {
		return parent + name
	}
	return parent + string(filepath.Separator) + name
}
