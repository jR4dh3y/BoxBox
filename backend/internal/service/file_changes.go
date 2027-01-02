package service

import (
	"context"
	"path"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// WithFileChanges tells changes of every change files makes, so indexed
// folders follow BoxBox's own writes at once, even where nothing watches them.
func WithFileChanges(files FileService, changes FileChanges) FileService {
	if changes == nil {
		return files
	}
	return notifyingFiles{FileService: files, changes: changes}
}

type notifyingFiles struct {
	FileService
	changes FileChanges
}

// changeNotifier is files wrapped by WithFileChanges. Uploads write through
// the filesystem underneath, so they report what they published here.
type changeNotifier interface {
	notifyChanged(paths ...string)
}

func (n notifyingFiles) notifyChanged(paths ...string) { n.changes.Changed(paths...) }

func (n notifyingFiles) List(ctx context.Context, p string) (*model.FileList, error) {
	list, err := n.FileService.List(ctx, p)
	if err == nil {
		n.changes.Listed(p)
	}
	return list, err
}

func (n notifyingFiles) after(err error, paths ...string) error {
	if err == nil {
		n.changes.Changed(paths...)
	}
	return err
}

func (n notifyingFiles) CreateDir(ctx context.Context, p string) error {
	return n.after(n.FileService.CreateDir(ctx, p), p)
}

func (n notifyingFiles) Rename(ctx context.Context, oldPath, newPath string) error {
	err := n.FileService.Rename(ctx, oldPath, newPath)
	if err == nil {
		n.changes.Moved(oldPath, newPath)
	}
	return err
}

func (n notifyingFiles) Delete(ctx context.Context, p string) error {
	return n.after(n.FileService.Delete(ctx, p), p)
}

func (n notifyingFiles) RemoveEmptyDirectory(ctx context.Context, p string) error {
	return n.after(n.FileService.RemoveEmptyDirectory(ctx, p), p)
}

func (n notifyingFiles) WriteFile(ctx context.Context, p string, content []byte) error {
	return n.after(n.FileService.WriteFile(ctx, p, content), p)
}

func (n notifyingFiles) CreateFile(ctx context.Context, p string) (WriteFile, error) {
	file, err := n.FileService.CreateFile(ctx, p)
	if err != nil {
		return nil, err
	}
	return closeNotice{WriteFile: file, done: func() { n.changes.Changed(p) }}, nil
}

type closeNotice struct {
	WriteFile
	done func()
}

func (c closeNotice) Close() error {
	err := c.WriteFile.Close()
	c.done()
	return err
}

func (n notifyingFiles) CreateLink(ctx context.Context, folder, name, target string) (*model.FileInfo, error) {
	info, err := n.FileService.CreateLink(ctx, folder, name, target)
	return info, n.after(err, path.Join(folder, name))
}

func (n notifyingFiles) SetHidden(ctx context.Context, p string, hidden bool) (*model.FileInfo, error) {
	info, err := n.FileService.SetHidden(ctx, p, hidden)
	return info, n.after(err, p)
}

func (n notifyingFiles) RenameBatch(ctx context.Context, items []BatchRename, apply bool) ([]BatchRenameResult, error) {
	results, err := n.FileService.RenameBatch(ctx, items, apply)
	var moves []catalog.PathMove
	for _, r := range results {
		if r.Status == RenameDone || (r.Status == RenameFailed && r.NewPath != "" && r.NewPath != r.Path) {
			moves = append(moves, catalog.PathMove{From: r.Path, To: r.NewPath})
		}
	}
	if len(moves) > 0 {
		n.changes.MovedBatch(moves)
	}
	return results, err
}
