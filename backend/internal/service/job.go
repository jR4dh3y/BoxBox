// Package service provides business logic for the file manager.
package service

import (
	"context"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"os"
	"path/filepath"
	"sync"
	"syscall"
	"time"
	"uuid"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/websocket"
)

// Job service errors
var (
	ErrJobQueueFull      = errors.New("job queue is full")
	ErrJobNotFound       = errors.New("job not found")
	ErrJobNotCancellable = errors.New("job cannot be cancelled")
	ErrInvalidJobType    = errors.New("invalid job type")
	ErrInvalidJobParams  = errors.New("invalid job parameters")
	// ErrNoSuchQuestion: the job is not waiting, or it asks another question now.
	ErrNoSuchQuestion = errors.New("job is not asking this question")
	// ErrInvalidJobAnswer: the answer does not fit the question.
	ErrInvalidJobAnswer = errors.New("answer does not fit the question")
)

// JobService defines the job operations service interface
type JobService interface {
	Watch(ctx context.Context) (<-chan model.Job, func())
	// Create creates a new background job
	Create(ctx context.Context, params model.JobParams) (*model.Job, error)
	// Get returns a job by ID
	Get(ctx context.Context, jobID string) (*model.Job, error)
	// List returns all jobs
	List(ctx context.Context) ([]*model.Job, error)
	// Cancel cancels a running job
	Cancel(ctx context.Context, jobID string) error
	// Answer replies to the question a waiting job asks and returns the job.
	Answer(ctx context.Context, jobID string, params model.JobAnswerParams) (*model.Job, error)
	// Start starts the job executor
	Start(ctx context.Context)
	// Stop stops the job executor
	Stop()
}

// runningJob tracks a job that is currently executing
type runningJob struct {
	cancel context.CancelFunc
	// answers holds at most one answer: Answer sends only after it moved the
	// job out of waiting, and the job takes it before asking again.
	answers chan model.JobAnswerParams
	// holdsSlot is whether the job holds one of the service's running slots.
	// Only the job's goroutine reads or writes it.
	holdsSlot bool
}

// jobService implements JobService
type jobService struct {
	events     JobEvents
	fs         filesystem.FS
	hub        *websocket.Hub
	jobs       sync.Map // map[string]*runningJob
	allJobs    sync.Map // map[string]*model.Job - stores all jobs including completed
	jobMu      sync.RWMutex
	jobEventMu sync.Mutex
	workQueue  chan *model.Job
	// slots has room for the configured number of workers: a job holds one
	// while it does work, and gives it back while it waits for an answer.
	slots  chan struct{}
	wg     sync.WaitGroup
	stopCh chan struct{}
	mounts *mounts
	authz  Authorizer
	walker Walker
	// identity is whom the kernel checks file access against; nil where unknown.
	identity *Identity
	// answerTimeout fails a job whose question nobody answers.
	answerTimeout time.Duration
	asking        *askingLimit
	archiveTemps  *ArchiveTemps
	changes       FileChanges
}

// JobServiceConfig holds configuration for the job service
type JobServiceConfig struct {
	Workers     int
	MountPoints []model.MountPoint
	// Mounts supplies a dynamic mount list; when non-nil it takes precedence over MountPoints.
	Mounts func() []model.MountPoint
	// Authorizer enforces per-user grants on job creation and re-checks during execution.
	Authorizer Authorizer
	// Identity is the NAS worker's, which files are reached as; nil means this process's.
	Identity *Identity
	// ArchiveTemps is where compress jobs record their unfinished archives; nil gives the service its own.
	ArchiveTemps *ArchiveTemps
	// Changes hears of the paths each finished job touched; nil when nothing listens.
	Changes FileChanges
}

// NewJobService creates a new job service
func NewJobService(fsys filesystem.FS, hub *websocket.Hub, cfg JobServiceConfig) JobService {
	workers := cfg.Workers
	if workers <= 0 {
		workers = config.DefaultJobWorkers
	}
	archiveTemps := cfg.ArchiveTemps
	if archiveTemps == nil {
		archiveTemps = NewArchiveTemps()
	}
	mountList := cfg.Mounts
	if mountList == nil {
		mountList = fixedMounts(cfg.MountPoints)
	}

	return &jobService{
		fs:        fsys,
		hub:       hub,
		workQueue: make(chan *model.Job, config.JobQueueSize),
		slots:     make(chan struct{}, workers),
		stopCh:    make(chan struct{}),
		mounts:    newMounts(fsys, mountList),
		authz:     cfg.Authorizer,
		walker:    NewWalker(fsys),
		identity:  actingIdentity(cfg.Identity),

		answerTimeout: config.JobAnswerTimeout,
		asking:        newAskingLimit(askingJobsPerOwner, askingJobsInAll),
		archiveTemps:  archiveTemps,
		changes:       cfg.Changes,
	}
}

// Start starts the job executor
func (s *jobService) Start(ctx context.Context) {
	s.wg.Go(func() {
		s.dispatch(ctx)
	})

	// Start cleanup goroutine
	s.wg.Go(func() {
		s.cleanupLoop(ctx)
	})
}

// Stop stops the job executor
func (s *jobService) Stop() {
	close(s.stopCh)
	s.wg.Wait()
}

// dispatch starts queued jobs in queue order, each once a running slot is
// free. A job gives its slot back while it waits for an answer, so questions
// nobody answers cannot hold up other jobs. Asking jobs past the asking
// limit wait, pending, until an asking job ends.
func (s *jobService) dispatch(ctx context.Context) {
	cancelled := func(job *model.Job) bool { return s.jobState(job) == model.JobStateCancelled }
	for {
		var job *model.Job
		select {
		case job = <-s.workQueue:
			if cancelled(job) {
				if job.Ask {
					<-s.asking.pending
				}
				continue
			}
			if job.Ask && !s.asking.admit(job) {
				continue
			}
		case <-s.asking.freed:
			if job = s.asking.next(cancelled); job == nil {
				continue
			}
			// More kept jobs may fit; look again.
			s.asking.wake()
		case <-ctx.Done():
			return
		case <-s.stopCh:
			return
		}
		// Taken only once a job needs it, so an answered job can take it back.
		if !s.takeSlot(ctx) {
			return
		}
		s.wg.Go(func() {
			if job.Ask {
				defer s.asking.release(job.Owner)
			}
			s.execute(ctx, job)
		})
	}
}

// takeSlot waits for a free running slot. It returns false when ctx ends or
// the service stops first.
func (s *jobService) takeSlot(ctx context.Context) bool {
	select {
	case s.slots <- struct{}{}:
		return true
	case <-ctx.Done():
	case <-s.stopCh:
	}
	return false
}

func (s *jobService) releaseSlot(rj *runningJob) {
	if rj.holdsSlot {
		rj.holdsSlot = false
		<-s.slots
	}
}

// cleanupLoop periodically creates cleanup jobs
func (s *jobService) cleanupLoop(ctx context.Context) {
	ticker := time.NewTicker(config.JobCleanupInterval)
	defer ticker.Stop()

	for {
		select {
		case <-ctx.Done():
			return
		case <-s.stopCh:
			return
		case <-ticker.C:
			s.cleanupHistory()
		}
	}
}

// cleanupHistory removes old completed jobs
func (s *jobService) cleanupHistory() {
	cutoff := time.Now().Add(-config.JobRetentionPeriod)
	s.allJobs.Range(func(key, value interface{}) bool {
		job := value.(*model.Job)
		snapshot := s.snapshotJob(job)
		if snapshot.State.IsTerminal() && snapshot.CompletedAt.Before(cutoff) {
			s.allJobs.Delete(key)
		}
		return true
	})
}

// Create creates a new background job
func (s *jobService) Create(ctx context.Context, params model.JobParams) (*model.Job, error) {
	// Validate job type
	if !params.Type.IsValid() {
		return nil, ErrInvalidJobType
	}
	if params.Ask && params.Type != model.JobTypeCopy && params.Type != model.JobTypeMove {
		return nil, ErrInvalidJobParams
	}
	// Chmod alone takes a mode, and no destination.
	chmod := params.Type == model.JobTypeChmod
	if chmod != (params.Mode != nil) || chmod && (*params.Mode > 0o777 || params.DestPath != "") {
		return nil, ErrInvalidJobParams
	}
	if chmod && !modesEditable {
		return nil, ErrModeUnsupported
	}
	if params.Type == model.JobTypeCompress {
		return s.createCompress(ctx, params)
	}

	// Validate parameters
	if params.SourcePath == "" || len(params.SourcePaths) > 0 {
		return nil, ErrInvalidJobParams
	}

	// Copy and move require destination path
	if (params.Type == model.JobTypeCopy || params.Type == model.JobTypeMove) && params.DestPath == "" {
		return nil, ErrInvalidJobParams
	}

	sourceMount, sourceFsPath, err := s.resolveJobPath(params.SourcePath, jobSourceAccess(params.Type))
	if err != nil {
		return nil, err
	}
	if err := s.checkJobPathAuth(ctx, authcontext.Username(ctx), params.SourcePath, sourceFsPath, jobSourceAction(params.Type)); err != nil {
		return nil, err
	}

	destFsPath := ""
	destRoot := ""
	var destMount *model.MountPoint
	if params.DestPath != "" {
		var resolvedDestPath string
		destMount, resolvedDestPath, err = s.resolveJobPath(params.DestPath, jobDestAccess(params.Ask))
		if err != nil {
			return nil, err
		}
		if err := s.checkJobPathAuth(ctx, authcontext.Username(ctx), params.DestPath, resolvedDestPath, ActionEdit); err != nil {
			return nil, err
		}
		if err := s.mounts.requireWritablePath(resolvedDestPath, true); err != nil {
			return nil, err
		}
		if destMount.ReadOnly {
			return nil, ErrPermissionDenied
		}
		destFsPath = resolvedDestPath
		destRoot = destMount.Path
	}

	if jobSourceAccess(params.Type) == writeEntry {
		if err := s.mounts.requireWritablePath(sourceFsPath, jobWritesSourceTree(params.Type)); err != nil {
			return nil, err
		}
	}
	if params.Type == model.JobTypeMove {
		// The worker checks again once the link is in place.
		if err := requireLinkWithinMountAt(s.fs, sourceFsPath, destRoot, destFsPath); err != nil {
			return nil, err
		}
	}

	// Create job
	job := &model.Job{
		ID:                 uuid.New().String(),
		Owner:              authcontext.Username(ctx),
		Type:               params.Type,
		State:              model.JobStatePending,
		Progress:           0,
		SourcePath:         params.SourcePath,
		DestPath:           params.DestPath,
		Ask:                params.Ask,
		ResolvedSourcePath: sourceFsPath,
		ResolvedDestPath:   destFsPath,
		ResolvedSourceRoot: sourceMount.Path,
		ResolvedDestRoot:   destRoot,
		CreatedAt:          time.Now(),
	}
	if chmod {
		job.Mode = *params.Mode
	}
	if job.Ask {
		select {
		case s.asking.pending <- struct{}{}:
		default:
			return nil, ErrJobQueueFull
		}
	}

	return s.enqueue(job), nil
}

// enqueue stores and announces a new job, then queues it for a worker.
func (s *jobService) enqueue(job *model.Job) *model.Job {
	job.Revision = 1
	// Store and announce before a worker can advance its state.
	s.allJobs.Store(job.ID, job)
	s.events.Publish(*job)

	// Queue job for execution
	select {
	case s.workQueue <- job:
		// Job queued successfully
	default:
		if job.Ask {
			<-s.asking.pending
		}
		// Queue is full, mark as failed
		snapshot := s.updateAndBroadcast(job, func(job *model.Job) bool {
			job.State = model.JobStateFailed
			job.Error = "job queue is full"
			job.CompletedAt = time.Now()
			return true
		})
		return snapshot
	}

	return s.snapshotJob(job)
}

// jobSourceAccess makes a move, delete or chmod act on a symlink itself, while a
// copy or compress reads what the link points to.
func jobSourceAccess(jobType model.JobType) pathAccess {
	if jobType == model.JobTypeCopy || jobType == model.JobTypeCompress {
		return readExisting
	}
	return writeEntry
}

// jobDestReplacesTree says whether a job's destination is a whole new item, so
// a read-only mount below it is refused; compress only adds a file to a folder.
func jobDestReplacesTree(jobType model.JobType) bool {
	return jobType != model.JobTypeCompress
}

// jobWritesSourceTree reports whether a read-only mount below a job's source refuses the
// whole job. A chmod checks each item instead and skips those on read-only mounts.
func jobWritesSourceTree(jobType model.JobType) bool {
	return jobType != model.JobTypeChmod
}

// jobDestAccess makes an asking job, which can replace what is at its
// destination, act on a link there instead of what the link points to.
func jobDestAccess(ask bool) pathAccess {
	if ask {
		return writeMaybeMissingEntry
	}
	return writeMaybeMissing
}

func jobSourceAction(jobType model.JobType) AccessAction {
	switch jobType {
	case model.JobTypeCopy, model.JobTypeCompress:
		return ActionDownload
	case model.JobTypeDelete:
		return ActionDelete
	default:
		return ActionEdit
	}
}

func (s *jobService) checkJobPathAuth(ctx context.Context, username, virtualPath, realPath string, action AccessAction) error {
	if s.authz == nil {
		return nil
	}
	return s.authz.CheckPath(ctx, username, virtualPath, realPath, action)
}

func (s *jobService) resolveJobPath(path string, access pathAccess) (*model.MountPoint, string, error) {
	mount, resolved, err := s.mounts.resolve(path, access)
	switch {
	case errors.Is(err, ErrMountPointNotFound):
		return nil, "", ErrMountPointNotFound
	case isMalformedPath(err):
		return nil, "", ErrInvalidJobParams
	}
	return mount, resolved, err
}

// Get returns a job by ID
func (s *jobService) Get(ctx context.Context, jobID string) (*model.Job, error) {
	if value, ok := s.allJobs.Load(jobID); ok {
		job := value.(*model.Job)
		if !canAccessJob(ctx, job) {
			return nil, ErrJobNotFound
		}
		return s.snapshotJob(job), nil
	}
	return nil, ErrJobNotFound
}

// List returns all jobs
func (s *jobService) List(ctx context.Context) ([]*model.Job, error) {
	var jobs []*model.Job
	s.allJobs.Range(func(key, value interface{}) bool {
		job := value.(*model.Job)
		if canAccessJob(ctx, job) {
			jobs = append(jobs, s.snapshotJob(job))
		}
		return true
	})
	return jobs, nil
}

// Cancel cancels a running job
func (s *jobService) Cancel(ctx context.Context, jobID string) error {
	// Check if job exists
	jobValue, ok := s.allJobs.Load(jobID)
	if !ok {
		return ErrJobNotFound
	}

	job := jobValue.(*model.Job)
	if !canAccessJob(ctx, job) {
		return ErrJobNotFound
	}
	cancelled := s.updateAndBroadcast(job, func(job *model.Job) bool {
		if job.State != model.JobStatePending && job.State != model.JobStateRunning && job.State != model.JobStateWaiting {
			return false
		}
		job.State = model.JobStateCancelled
		job.Question = nil
		job.CompletedAt = time.Now()
		return true
	})
	if cancelled == nil {
		return ErrJobNotCancellable
	}

	if cancelled.Ask {
		s.asking.wake()
	}
	// If job is running or waiting, cancel it
	if rj, ok := s.jobs.Load(jobID); ok {
		runningJob := rj.(*runningJob)
		runningJob.cancel()
	}

	return nil
}

func canAccessJob(ctx context.Context, job *model.Job) bool {
	username := authcontext.Username(ctx)
	// Empty identities are retained for internal callers and existing service
	// tests; HTTP requests always receive an authenticated identity.
	return username == "" || job.Owner == username
}

// execute runs a job in the running slot dispatch took for it.
func (s *jobService) execute(ctx context.Context, job *model.Job) {
	// Create cancellable context for this job
	jobCtx, cancel := context.WithCancel(ctx)
	rj := &runningJob{cancel: cancel, answers: make(chan model.JobAnswerParams, 1), holdsSlot: true}
	defer s.releaseSlot(rj)
	if s.jobState(job) == model.JobStateCancelled {
		cancel()
		return
	}
	s.jobs.Store(job.ID, rj)
	defer func() {
		s.jobs.Delete(job.ID)
		cancel()
	}()

	started := s.updateAndBroadcast(job, func(job *model.Job) bool {
		if job.State == model.JobStateCancelled {
			return false
		}
		job.State = model.JobStateRunning
		job.StartedAt = time.Now()
		return true
	})
	if started == nil {
		return
	}
	err := s.revalidateJobPaths(job)
	if err != nil {
		s.updateAndBroadcast(job, func(job *model.Job) bool {
			job.State = model.JobStateFailed
			job.Error = err.Error()
			job.CompletedAt = time.Now()
			return true
		})
		return
	}
	switch {
	case started.Ask:
		err = s.executeAskingTransfer(jobCtx, job, rj)
	case started.Type == model.JobTypeCopy:
		err = s.executeCopy(jobCtx, job)
	case started.Type == model.JobTypeMove:
		err = s.executeMove(jobCtx, job)
	case started.Type == model.JobTypeDelete:
		err = s.executeDelete(jobCtx, job)
	case started.Type == model.JobTypeChmod:
		err = s.executeChmod(jobCtx, job)
	case started.Type == model.JobTypeCompress:
		err = s.executeCompress(jobCtx, job)
	default:
		err = ErrInvalidJobType
	}

	// Check if cancelled
	if jobCtx.Err() == context.Canceled {
		// Job was cancelled, cleanup is handled by cancel
		return
	}

	if s.changes != nil {
		if !started.Ask && started.Type == model.JobTypeMove && err == nil {
			s.changes.Moved(job.SourcePath, job.DestPath)
		} else {
			// A partial copy or move changed files too, so even failed jobs report.
			s.changes.Changed(append([]string{job.SourcePath, job.DestPath}, job.SourcePaths...)...)
		}
	}
	s.updateAndBroadcast(job, func(job *model.Job) bool {
		// Cancelled, or failed by an unanswered question.
		if job.State.IsTerminal() {
			return false
		}
		if err != nil {
			job.State = model.JobStateFailed
			job.Error = jobFailure(err)
		} else {
			job.State = model.JobStateCompleted
			job.Progress = 100
		}
		job.CompletedAt = time.Now()
		return true
	})
}

func (s *jobService) revalidateJobPaths(job *model.Job) error {
	s.jobMu.RLock()
	owner := job.Owner
	sourceVirtual := job.SourcePath
	destVirtual := job.DestPath
	sourceVirtuals := append([]string(nil), job.SourcePaths...)
	sourceRoot := job.ResolvedSourceRoot
	sourcePath := job.ResolvedSourcePath
	destinationRoot := job.ResolvedDestRoot
	destinationPath := job.ResolvedDestPath
	s.jobMu.RUnlock()

	sourceMount := &model.MountPoint{Path: sourceRoot}
	source, err := resolveExistingPathWithinMount(s.fs, sourceMount, sourcePath)
	if err != nil {
		return err
	}
	if err := s.checkJobPathAuth(context.Background(), owner, sourceVirtual, source, jobSourceAction(job.Type)); err != nil {
		return err
	}
	if jobSourceAccess(job.Type) == writeEntry {
		source, err = resolveEntryWithinMount(s.fs, sourceMount, job.ResolvedSourcePath)
		if err != nil {
			return err
		}
		if err := s.mounts.requireWritablePath(source, jobWritesSourceTree(job.Type)); err != nil {
			return err
		}
	}

	var destination string
	if destinationPath != "" {
		destMount := &model.MountPoint{Path: destinationRoot}
		resolve := resolveWritablePathWithinMount
		if jobDestAccess(job.Ask) == writeMaybeMissingEntry {
			resolve = resolveWritableEntryWithinMount
		}
		destination, err = resolve(s.fs, destMount, destinationPath)
		if err != nil {
			return err
		}
		if err := s.checkJobPathAuth(context.Background(), owner, destVirtual, destination, ActionEdit); err != nil {
			return err
		}
		if err := s.mounts.requireWritablePath(destination, jobDestReplacesTree(job.Type)); err != nil {
			return err
		}
	}

	sources, err := s.revalidateCompressSources(job)
	if err != nil {
		return err
	}
	for i, sv := range sourceVirtuals {
		realSrc := ""
		if i < len(sources) {
			realSrc = sources[i].Path
		}
		if err := s.checkJobPathAuth(context.Background(), owner, sv, realSrc, ActionDownload); err != nil {
			return err
		}
	}

	s.jobMu.Lock()
	job.ResolvedSourcePath = source
	if sources != nil {
		job.ResolvedSources = sources
	}
	if destinationPath != "" {
		job.ResolvedDestPath = destination
	}
	s.jobMu.Unlock()
	return nil
}

// executeCopy copies a file or directory
func (s *jobService) executeCopy(ctx context.Context, job *model.Job) error {
	sourcePath := jobSourcePath(job)
	srcInfo, err := s.fs.Stat(sourcePath)
	if err != nil {
		return err
	}

	if srcInfo.IsDir() {
		return s.copyDir(ctx, job)
	}
	return s.copyFile(ctx, sourcePath, jobDestPath(job), job.ResolvedSourceRoot, s.byteProgress(job, srcInfo.Size()).add)
}

// byteCounter reports copied bytes as the job percentage. Only the job's
// worker uses it.
type byteCounter struct {
	s     *jobService
	job   *model.Job
	total int64
	done  int64
}

// byteProgress records the copy size and returns its counter.
func (s *jobService) byteProgress(job *model.Job, total int64) *byteCounter {
	s.updateJobIf(job, func(job *model.Job) bool {
		job.BytesTotal = total
		return true
	})
	return &byteCounter{s: s, job: job, total: total}
}

func (c *byteCounter) add(n int64) {
	c.done += n
	if c.total > 0 {
		c.s.updateProgress(c.job, int(float64(min(c.done, c.total))/float64(c.total)*100))
	}
}

// copyFile copies one file to destPath, which must not exist, and reports each
// written chunk to onCopied. A copy that fails removes the file it created.
func (s *jobService) copyFile(ctx context.Context, sourcePath, destPath, sourceRoot string, onCopied func(int64)) (err error) {
	src, err := s.fs.Open(sourcePath)
	if err != nil {
		return err
	}
	defer src.Close()
	if sourceRoot != "" {
		if err := verifyOpenFileWithinMount(s.fs, &model.MountPoint{Path: sourceRoot}, src); err != nil {
			return err
		}
	}

	// Ensure destination directory exists
	destDir := filepath.Dir(destPath)
	if err := s.fs.MkdirAll(destDir, 0755); err != nil {
		return err
	}

	srcInfo, err := src.Stat()
	if err != nil {
		return err
	}
	dst, err := s.fs.OpenFile(destPath, os.O_WRONLY|os.O_CREATE|os.O_EXCL, srcInfo.Mode().Perm())
	if err != nil {
		return err
	}
	created, statErr := dst.Stat()
	defer func() {
		// Write-back errors on network filesystems surface here; a move must
		// not remove its source after one.
		if closeErr := dst.Close(); err == nil {
			err = closeErr
		}
		// Another writer may have replaced the name while this file was open.
		if err != nil && statErr == nil {
			if current, e := s.fs.Lstat(destPath); e == nil && filesystem.SameFile(created, current) {
				_ = s.fs.Remove(destPath)
			}
		}
	}()

	buf := make([]byte, 1024*1024) // 1MB buffer

	for {
		select {
		case <-ctx.Done():
			return ctx.Err()
		default:
		}

		n, readErr := src.Read(buf)
		if n > 0 {
			_, writeErr := dst.Write(buf[:n])
			if writeErr != nil {
				return writeErr
			}
			onCopied(int64(n))
		}
		if readErr == io.EOF {
			break
		}
		if readErr != nil {
			return readErr
		}
	}

	// OpenFile's mode is reduced by the umask; set the source's bits exactly.
	return s.fs.ChmodFile(dst, srcInfo.Mode().Perm())
}

// copyDir builds one traversal manifest, then copies without walking the
// directory tree a second time; progress counts bytes across every file.
func (s *jobService) copyDir(ctx context.Context, job *model.Job) error {
	sourcePath := jobSourcePath(job)
	destPath := jobDestPath(job)
	manifest, _, err := s.collectManifest(ctx, sourcePath, true)
	if err != nil {
		return err
	}
	if err := s.fs.MkdirAll(filepath.Dir(destPath), 0o755); err != nil {
		return err
	}
	// Claim the destination exclusively so a race cannot merge into another folder.
	if err := s.fs.Mkdir(destPath, 0o755); err != nil {
		return err
	}

	var totalBytes int64
	for _, entry := range manifest {
		if entry.Metadata.Mode().IsRegular() {
			totalBytes += entry.Metadata.Size()
		}
	}
	onCopied := s.byteProgress(job, totalBytes).add
	for _, entry := range manifest {
		if err := ctx.Err(); err != nil {
			return err
		}
		targetPath := filepath.Join(destPath, entry.RelativePath)
		if entry.Metadata.IsDir() {
			if err := s.fs.MkdirAll(targetPath, entry.Metadata.Mode().Perm()); err != nil {
				return err
			}
			continue
		}
		if entry.Metadata.Mode()&os.ModeSymlink != 0 {
			target, err := s.fs.Readlink(entry.Path)
			if err != nil {
				return err
			}
			if err := s.fs.Symlink(target, targetPath); err != nil {
				return err
			}
			continue
		}

		if err := s.copyFile(ctx, entry.Path, targetPath, job.ResolvedSourceRoot, onCopied); err != nil {
			return err
		}
	}
	return nil
}

// executeMove moves a file or directory
func (s *jobService) executeMove(ctx context.Context, job *model.Job) error {
	sourcePath := jobSourcePath(job)
	destPath := jobDestPath(job)

	// Try simple rename first (works if on same filesystem)
	err := s.fs.RenameNoReplace(sourcePath, destPath)
	if err == nil {
		if err := requireLinkWithinMountAt(s.fs, destPath, job.ResolvedDestRoot, destPath); err != nil {
			return errors.Join(err, s.fs.RenameNoReplace(destPath, sourcePath))
		}
		s.updateProgress(job, 100)
		return nil
	}
	if errors.Is(err, fs.ErrExist) {
		return ErrPathExists
	}
	if !errors.Is(err, syscall.EXDEV) {
		return err
	}

	// If rename fails, fall back to copy + delete
	srcInfo, err := s.fs.Stat(sourcePath)
	if err != nil {
		return err
	}

	// Copy first
	if srcInfo.IsDir() {
		if err := s.copyDir(ctx, job); err != nil {
			return err
		}
	} else {
		if err := s.copyFile(ctx, sourcePath, destPath, job.ResolvedSourceRoot, s.byteProgress(job, srcInfo.Size()).add); err != nil {
			return err
		}
	}

	// Check for cancellation before deleting source
	select {
	case <-ctx.Done():
		// Cleanup destination on cancellation
		s.fs.RemoveAll(destPath)
		return ctx.Err()
	default:
	}

	// The copy is complete; a failure from here on must not hide that.
	if err := s.fs.RemoveAll(sourcePath); err != nil {
		return fmt.Errorf("%w: %w", errMoveSourceRemains, err)
	}
	return nil
}

// errMoveSourceRemains means a cross-filesystem move copied everything but
// could not finish removing the source.
var errMoveSourceRemains = errors.New("the destination is complete, but the source could not be fully removed")

// jobFailure tells the user what state a failed job left behind. A worker that
// stopped mid-call may or may not have done that step, and nothing retries it.
func jobFailure(err error) string {
	if errors.Is(err, filesystem.ErrWorkerUnavailable) {
		return "The file worker stopped during this job, so its last step may or may not have happened. Check the destination before trying again: " + err.Error()
	}
	return err.Error()
}

// executeDelete deletes a file or directory
func (s *jobService) executeDelete(ctx context.Context, job *model.Job) error {
	sourcePath := jobSourcePath(job)
	info, err := s.fs.Lstat(sourcePath)
	if err != nil {
		return err
	}

	if info.IsDir() {
		return s.deleteDir(ctx, job)
	}

	// Simple file delete
	if err := s.fs.Remove(sourcePath); err != nil {
		return err
	}
	s.updateProgress(job, 100)
	return nil
}

// deleteDir uses the same traversal manifest as copy and removes entries in
// reverse order so child paths are deleted before their parents.
func (s *jobService) deleteDir(ctx context.Context, job *model.Job) error {
	sourcePath := jobSourcePath(job)
	// Symlinks below the folder are removed as entries, never followed.
	manifest, totalFiles, err := s.collectManifest(ctx, sourcePath, true)
	if err != nil {
		return err
	}
	deletedFiles := 0
	for index := len(manifest) - 1; index >= 0; index-- {
		if err := ctx.Err(); err != nil {
			return err
		}
		entry := manifest[index]
		if err := s.fs.Remove(entry.Path); err != nil {
			return err
		}
		if !entry.Metadata.IsDir() {
			deletedFiles++
			if totalFiles > 0 {
				progress := int(float64(deletedFiles) / float64(totalFiles) * 100)
				s.updateProgress(job, progress)
			}
		}
	}
	return s.fs.Remove(sourcePath)
}

func (s *jobService) collectManifest(ctx context.Context, root string, includeSymlinks bool) ([]WalkEntry, int, error) {
	manifest := make([]WalkEntry, 0, 128)
	fileCount := 0
	options := WalkOptions{IncludeHidden: true, LoadMetadata: true, IncludeSymlinks: includeSymlinks}
	err := s.walker.Walk(ctx, root, options, func(entry WalkEntry) error {
		manifest = append(manifest, entry)
		if !entry.Metadata.IsDir() {
			fileCount++
		}
		return nil
	})
	if err != nil {
		return nil, 0, err
	}
	return manifest, fileCount, nil
}

func jobSourcePath(job *model.Job) string {
	if job.ResolvedSourcePath != "" {
		return job.ResolvedSourcePath
	}
	return job.SourcePath
}

func jobDestPath(job *model.Job) string {
	if job.ResolvedDestPath != "" {
		return job.ResolvedDestPath
	}
	return job.DestPath
}

func (s *jobService) snapshotJob(job *model.Job) *model.Job {
	s.jobMu.RLock()
	defer s.jobMu.RUnlock()
	snapshot := *job
	return &snapshot
}

func (s *jobService) jobState(job *model.Job) model.JobState {
	s.jobMu.RLock()
	defer s.jobMu.RUnlock()
	return job.State
}

func (s *jobService) updateJobIf(job *model.Job, update func(*model.Job) bool) *model.Job {
	s.jobMu.Lock()
	defer s.jobMu.Unlock()
	if !update(job) {
		return nil
	}
	job.Revision++
	snapshot := *job
	return &snapshot
}

func (s *jobService) updateAndBroadcast(
	job *model.Job,
	update func(*model.Job) bool,
) *model.Job {
	s.jobEventMu.Lock()
	defer s.jobEventMu.Unlock()
	snapshot := s.updateJobIf(job, update)
	if snapshot != nil {
		s.broadcastUpdate(snapshot)
	}
	return snapshot
}

func (s *jobService) updateProgress(job *model.Job, progress int) {
	s.updateAndBroadcast(job, func(job *model.Job) bool {
		if job.State.IsTerminal() || job.Progress == progress {
			return false
		}
		job.Progress = progress
		return true
	})
}

// broadcastUpdate sends a job update via WebSocket
func (s *jobService) Watch(ctx context.Context) (<-chan model.Job, func()) {
	return s.events.Watch(ctx)
}

func (s *jobService) broadcastUpdate(job *model.Job) {
	s.events.Publish(*job)
	if s.hub != nil {
		s.hub.BroadcastJobUpdate(job)
	}
}
