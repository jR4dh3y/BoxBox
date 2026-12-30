package service

import (
	"context"
	"errors"
	"io/fs"
	"path/filepath"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

// ErrCrossMountLink refuses a link to another mount: each mount maps to its own
// real root, so a link between them would leave the folder it was made in.
var ErrCrossMountLink = errors.New("link target is on another mount")

// ErrLinkLeavesMount refuses to put a symlink where its relative target would
// point outside the mount.
var ErrLinkLeavesMount = errors.New("the link would point outside its mount from there")

// ErrLinkNamesItself refuses to put a symlink where its target would be the
// link itself, which no client could open.
var ErrLinkNamesItself = errors.New("the link would point to itself from there")

// linkResolver says what a listed symlink points to, so a client can open a
// link to a folder as a folder. A link that dangles or leaves the mount has no
// target. The mount root is resolved once, on the first link.
type linkResolver struct {
	fs    filesystem.FS
	mount *model.MountPoint
	root  string
	err   error
}

func (r *linkResolver) target(link string) model.LinkTarget {
	if r.root == "" && r.err == nil {
		r.root, r.err = r.fs.EvalSymlinks(r.mount.Path)
	}
	if r.err != nil {
		return model.NoLinkTarget
	}
	resolved, err := r.fs.EvalSymlinks(link)
	if err != nil || !pathWithinRoot(r.root, resolved) {
		return model.NoLinkTarget
	}
	info, err := r.fs.Stat(resolved)
	if err != nil {
		return model.NoLinkTarget
	}
	if info.IsDir() {
		return model.LinkToFolder
	}
	return model.LinkToFile
}

// requireLinkWithinMountAt checks that the entry at link, when it is a symlink,
// points inside the mount at root once it sits at the real path at: a relative
// target means something else after the link moves. link and at may be equal.
func requireLinkWithinMountAt(fsys filesystem.FS, link, root, at string) error {
	info, err := fsys.Lstat(link)
	if err != nil {
		return err
	}
	if info.Mode()&fs.ModeSymlink == 0 {
		return nil
	}
	target, err := fsys.Readlink(link)
	if err != nil {
		return err
	}
	if !filepath.IsAbs(target) {
		target = filepath.Join(filepath.Dir(at), target)
	}
	// Checked by text, so a move refuses it before it replaces anything at at.
	if pathWithinRoot(at, target) {
		return ErrLinkNamesItself
	}
	mount := &model.MountPoint{Path: root}
	if link == at {
		_, err := resolveExistingPathWithinMount(fsys, mount, at)
		if !errors.Is(err, ErrPathNotFound) {
			return linkLeavesMount(err)
		}
	}
	// A link not in place yet, or one that dangles, is checked by its text:
	// the part of the target that exists must be inside the mount.
	_, err = resolveWritablePathWithinMount(fsys, mount, target)
	return linkLeavesMount(err)
}

func linkLeavesMount(err error) error {
	if errors.Is(err, ErrPermissionDenied) {
		return ErrLinkLeavesMount
	}
	return err
}

// CreateLink makes a symlink in folder to target, two virtual paths on one
// mount. The link stores the target relative to the folder, so no host path is
// written. It never replaces an entry: when name is taken it takes the first
// free "name 2", "name 3", ... The result is described as List describes it.
func (s *fileService) CreateLink(ctx context.Context, folder, name, target string) (*model.FileInfo, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	folderMount, folderPath, err := s.resolveAuth(ctx, folder, writeExisting, ActionEdit)
	if err != nil {
		return nil, err
	}
	if info, err := s.fs.Stat(folderPath); err != nil {
		return nil, err
	} else if !info.IsDir() {
		return nil, ErrNotDirectory
	}
	targetMount, targetPath, err := s.resolveAuth(ctx, target, readEntry, ActionView)
	if err != nil {
		return nil, err
	}
	if targetMount.Name != folderMount.Name {
		return nil, ErrCrossMountLink
	}
	relative, err := filepath.Rel(folderPath, targetPath)
	if err != nil {
		return nil, err
	}
	targetInfo, err := s.fs.Stat(targetPath)
	if err != nil {
		return nil, err
	}

	created, err := claimUnusedName(name, targetInfo.IsDir(), func(candidate string) error {
		link := filepath.Join(folderPath, candidate)
		// The name may be the missing root of a read-only mount below the folder.
		if err := s.mounts.requireWritablePath(link, false); err != nil {
			return err
		}
		return s.fs.Symlink(relative, link)
	})
	if err != nil {
		return nil, err
	}
	if err := s.requireLinkLanded(folderPath, created); err != nil {
		return nil, err
	}
	link := filepath.Join(folderPath, created)
	entry, err := s.fs.Lstat(link)
	if err != nil {
		return nil, err
	}
	resolver := linkResolver{fs: s.fs, mount: folderMount}
	info := fileutil.ToFileInfoWithPermissions(
		created,
		joinListingPath(filepath.Clean(folder), created),
		entry,
		entry.Mode().String(),
	)
	info.Link = resolver.target(link)
	return &info, nil
}

// requireLinkLanded removes the link just made as name in folder, a real path,
// unless folder is still that real folder and the link may be written there:
// the folder can be swapped for a link into a read-only mount after its check.
func (s *fileService) requireLinkLanded(folder, name string) error {
	actual, err := s.fs.EvalSymlinks(folder)
	if err == nil && actual != folder {
		err = ErrPermissionDenied
	}
	if err == nil {
		err = s.mounts.requireWritablePath(filepath.Join(actual, name), false)
	}
	if err == nil {
		return nil
	}
	// Removed through the same path it was made by, and only if it is a link.
	removeErr := s.fs.RemoveFileWithin(folder, name, func(info fs.FileInfo) error {
		if info.Mode()&fs.ModeSymlink == 0 {
			return ErrPermissionDenied
		}
		return nil
	})
	return errors.Join(err, removeErr)
}
