package service

import (
	"context"
	"errors"
	"io/fs"
	"os"
	"path"
	"path/filepath"
	"slices"
	"time"
	"uuid"

	"github.com/spf13/afero"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// compressTempPrefix starts the hidden name an archive is written under before
// it is published, so an unfinished archive never shows under its real name.
const compressTempPrefix = ".boxbox-archive-"

// maxCompressSources matches the most items Properties accepts in one request.
const maxCompressSources = MaxPropertiesPaths

// compressArchiveName is the name an archive starts from, as the desktop app
// picks it: one item keeps its name without the extension (a folder or a
// dotfile keeps it whole), and several make Archive.zip.
func compressArchiveName(sourcePaths []string, firstIsDir bool) string {
	if len(sourcePaths) != 1 {
		return "Archive.zip"
	}
	name := path.Base(sourcePaths[0])
	return name[:basenameEnd(name, firstIsDir)] + ".zip"
}

func (s *jobService) createCompress(ctx context.Context, params model.JobParams) (*model.Job, error) {
	if params.SourcePath != "" || len(params.SourcePaths) == 0 || len(params.SourcePaths) > maxCompressSources {
		return nil, ErrInvalidJobParams
	}
	sources := make([]model.ResolvedSource, len(params.SourcePaths))
	owner := authcontext.Username(ctx)
	for i, sourcePath := range params.SourcePaths {
		mount, resolved, err := s.resolveJobPath(sourcePath, readExisting)
		if err != nil {
			return nil, err
		}
		if err := s.checkJobPathAuth(ctx, owner, sourcePath, resolved, ActionDownload); err != nil {
			return nil, err
		}
		if s.archiveTemps.active() {
			info, err := s.fs.Stat(resolved)
			if err != nil {
				return nil, err
			}
			if s.archiveTemps.live(resolved, info) {
				return nil, ErrArchiveUnfinished
			}
		}
		sources[i] = model.ResolvedSource{Path: resolved, Root: mount.Path}
	}

	folder := params.DestPath
	if folder == "" {
		folder = path.Dir(params.SourcePaths[0])
	}
	folder = path.Clean(folder)
	destMount, destPath, err := s.resolveJobPath(folder, writeExisting)
	if err != nil {
		return nil, err
	}
	if err := s.checkJobPathAuth(ctx, owner, folder, destPath, ActionEdit); err != nil {
		return nil, err
	}
	if info, err := s.fs.Stat(destPath); err != nil {
		return nil, err
	} else if !info.IsDir() {
		return nil, ErrNotDirectory
	}
	first, err := s.fs.Stat(sources[0].Path)
	if err != nil {
		return nil, err
	}
	name, err := claimUnusedName(compressArchiveName(params.SourcePaths, first.IsDir()), false, func(candidate string) error {
		archive := filepath.Join(destPath, candidate)
		// The name may be the missing root of a read-only mount below the folder.
		if err := s.mounts.requireWritablePath(archive, false); err != nil {
			return err
		}
		_, err := s.fs.Lstat(archive)
		if err == nil {
			return fs.ErrExist
		}
		if errors.Is(err, fs.ErrNotExist) {
			return nil
		}
		return err
	})
	if err != nil {
		return nil, err
	}

	job := &model.Job{
		ID:                 uuid.New().String(),
		Owner:              authcontext.Username(ctx),
		Type:               model.JobTypeCompress,
		State:              model.JobStatePending,
		SourcePath:         params.SourcePaths[0],
		SourcePaths:        slices.Clone(params.SourcePaths),
		DestPath:           path.Join(folder, name),
		ResolvedSourcePath: sources[0].Path,
		ResolvedSourceRoot: sources[0].Root,
		ResolvedSources:    sources,
		ResolvedDestPath:   destPath,
		ResolvedDestRoot:   destMount.Path,
		CreatedAt:          time.Now(),
	}
	return s.enqueue(job), nil
}

func (s *jobService) revalidateCompressSources(job *model.Job) ([]model.ResolvedSource, error) {
	if job.Type != model.JobTypeCompress {
		return nil, nil
	}
	s.jobMu.RLock()
	current := job.ResolvedSources
	s.jobMu.RUnlock()
	sources := make([]model.ResolvedSource, len(current))
	for i, source := range current {
		resolved, err := resolveExistingPathWithinMount(s.fs, &model.MountPoint{Path: source.Root}, source.Path)
		if err != nil {
			return nil, err
		}
		sources[i] = model.ResolvedSource{Path: resolved, Root: source.Root}
	}
	return sources, nil
}

// executeCompress writes the archive under a hidden name in the destination,
// then publishes it at the first free name without replacing anything and
// completes the job. A failed or cancelled job removes the unfinished file.
func (s *jobService) executeCompress(ctx context.Context, job *model.Job) error {
	s.jobMu.RLock()
	resolved := job.ResolvedSources
	sourcePaths := job.SourcePaths
	folder := job.ResolvedDestPath
	destRoot := job.ResolvedDestRoot
	virtualFolder := path.Dir(job.DestPath)
	s.jobMu.RUnlock()

	sources := make([]archiveSource, len(resolved))
	for i, source := range resolved {
		sources[i] = archiveSource{path: source.Path, boundary: source.Root, name: path.Base(sourcePaths[i])}
	}
	// Planned before the archive file exists, so the archive never lists itself.
	plan, err := planArchive(ctx, s.fs, sources, s.archiveTemps)
	if err != nil {
		return err
	}

	temporary := filepath.Join(folder, compressTempPrefix+uuid.New().String())
	// Claimed before the file exists, so no other job's plan can take it in.
	s.archiveTemps.add(temporary, nil)
	defer s.archiveTemps.remove(temporary)
	file, err := s.fs.OpenFile(temporary, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o644)
	if err != nil {
		return err
	}
	// Where the archive really is: a rename of the folder moves it, and a swap
	// of the folder for a link puts it elsewhere. Cleanup follows it.
	at := s.archiveLocation(file, temporary)
	open, published := true, false
	defer func() {
		if open {
			at = s.archiveLocation(file, temporary)
			_ = file.Close()
		}
		if !published && at != "" {
			_ = s.fs.Remove(at)
		}
	}()
	if at == "" {
		return ErrPathNotFound
	}
	identity, err := file.Stat()
	if err != nil {
		return err
	}
	s.archiveTemps.add(temporary, identity)
	// The folder was checked before the plan, which can take minutes.
	if err := verifyOpenFileWithinMount(s.fs, &model.MountPoint{Path: destRoot}, file); err != nil {
		return err
	}
	if err := s.mounts.requireWritablePath(at, false); err != nil {
		return err
	}
	writeErr := plan.write(ctx, file, s.byteProgress(job, plan.fileBytes()).add)
	at = s.archiveLocation(file, temporary)
	open = false
	if err := errors.Join(writeErr, file.Close()); err != nil {
		return err
	}
	if err := ctx.Err(); err != nil {
		return err
	}
	if at == "" {
		return ErrPathNotFound
	}
	// The job reports the archive by its virtual path in the folder it was given.
	if filepath.Dir(at) != folder {
		return errArchiveFolderMoved
	}

	// What was written, so a cancelled job takes back only its own archive.
	written, err := s.fs.Lstat(at)
	if err != nil {
		return err
	}
	name := compressArchiveName(sourcePaths, plan.entries[0].info.IsDir())
	final, err := claimUnusedName(name, false, func(candidate string) error {
		// The search can try thousands of names on a slow NAS.
		if err := ctx.Err(); err != nil {
			return err
		}
		archive := filepath.Join(folder, candidate)
		if err := s.mounts.requireWritablePath(archive, false); err != nil {
			return err
		}
		return s.fs.RenameNoReplace(at, archive)
	})
	if err != nil {
		return err
	}
	published = true
	// Completed in the same step that names the archive, so Cancel either
	// comes first and the archive goes, or finds the job already done.
	completed := s.updateAndBroadcast(job, func(job *model.Job) bool {
		if job.State.IsTerminal() {
			return false
		}
		job.DestPath = path.Join(virtualFolder, final)
		job.State = model.JobStateCompleted
		job.Progress = 100
		job.CompletedAt = time.Now()
		return true
	})
	if completed == nil {
		archive := filepath.Join(folder, final)
		// Without a file identity the name may already be someone else's file.
		if info, err := s.fs.Lstat(archive); err == nil && filesystem.SameFile(info, written) {
			_ = s.fs.Remove(archive)
		}
		return context.Canceled
	}
	return nil
}

// errArchiveFolderMoved fails a compress job whose folder was renamed or
// replaced while the archive was written.
var errArchiveFolderMoved = errors.New("the folder moved while the archive was written")

// archiveLocation is the real path of the open archive, or "" once it was
// deleted. Without a descriptor path it is temporary in its folder resolved again.
func (s *jobService) archiveLocation(file afero.File, temporary string) string {
	if at, deleted, ok := openFilePath(file); ok {
		if deleted {
			return ""
		}
		return at
	}
	folder, err := s.fs.EvalSymlinks(filepath.Dir(temporary))
	if err != nil {
		return temporary
	}
	return filepath.Join(folder, filepath.Base(temporary))
}
