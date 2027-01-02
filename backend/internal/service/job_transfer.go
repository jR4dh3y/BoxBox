package service

import (
	"context"
	"crypto/rand"
	"errors"
	"fmt"
	"io/fs"
	"maps"
	"os"
	"path"
	"path/filepath"
	"strings"
	"syscall"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

var (
	errIntoItself   = errors.New("a folder cannot be copied or moved into itself")
	errSpecialEntry = errors.New("only files, folders and links can be transferred")
	// errTaken means another writer took a free name, or changed a taken
	// one; put looks at the name again.
	errTaken = errors.New("the name was taken during the transfer")
	// errFolderChanged means a folder on an item's path is no longer the real
	// folder the job resolved, such as one swapped for a link.
	errFolderChanged = errors.New("a folder on the way changed during the transfer")
)

// conflictKinds is whether a conflict's existing and incoming entries are
// folders. An answer for the rest applies only to conflicts of the same
// kinds, so a Replace given for two files never removes a folder.
type conflictKinds struct{ existingDir, incomingDir bool }

// answerPolicy keeps the answers that apply to the rest of one job. A failure
// remembers only Skip, so a remembered Retry cannot loop for ever.
type answerPolicy struct {
	conflicts    map[conflictKinds]model.JobAnswer
	skipFailures bool
}

// askingTransfer is one copy or move that asks about taken names, failed
// steps and too little space instead of failing. The worker goroutine owns it.
type askingTransfer struct {
	s    *jobService
	ctx  context.Context
	job  *model.Job
	run  *runningJob
	move bool

	sourceRoot, destRoot string
	// Real paths of the mount roots.
	sourceReal, destReal string
	// Real parent folders of the job's paths and their virtual names, for questions.
	sourceDir, sourceVirtualDir string
	destDir, destVirtualDir     string

	// children lists each source folder's entries from one traversal; sizes
	// holds the bytes of regular files below each source folder. A move reads
	// them only when a rename cannot do the work. A folder that could not be
	// listed is in unreadable, and an entry whose metadata could not be read
	// is in unstatted with no Metadata; each asks when its turn comes.
	root       string
	rootInfo   fs.FileInfo
	treeLoaded bool
	children   map[string][]WalkEntry
	sizes      map[string]int64
	unreadable map[string]error
	unstatted  map[string]error
	counter    *byteCounter
	// spaceChecked is set once a move knows it crosses filesystems.
	spaceChecked bool
	policy       answerPolicy
	skipped      int
	// sourcesRemoved counts the items a move took from the source, so a
	// failed replace knows whether its partial item can go.
	sourcesRemoved int
	// moved records each completed move's virtual source and actual destination
	// (after conflict renames) so saved collections follow moved items.
	moved []catalog.PathMove
}

func (t *askingTransfer) recordMoved(source, target string) {
	if !t.move {
		return
	}
	from := model.NormalizeGrantPath(t.virtualSource(source))
	to := model.NormalizeGrantPath(t.virtualDest(target))
	if from != "" && to != "" && from != to {
		t.moved = append(t.moved, catalog.PathMove{From: from, To: to})
	}
}

// executeAskingTransfer copies or moves the job's item, asking as it goes.
func (s *jobService) executeAskingTransfer(ctx context.Context, job *model.Job, run *runningJob) error {
	source, target := jobSourcePath(job), jobDestPath(job)
	t := &askingTransfer{
		s: s, ctx: ctx, job: job, run: run,
		move:       job.Type == model.JobTypeMove,
		sourceRoot: job.ResolvedSourceRoot, destRoot: job.ResolvedDestRoot,
		sourceDir: filepath.Dir(source), sourceVirtualDir: path.Dir(job.SourcePath),
		destDir: filepath.Dir(target), destVirtualDir: path.Dir(job.DestPath),
		root:       source,
		children:   map[string][]WalkEntry{},
		sizes:      map[string]int64{},
		unreadable: map[string]error{},
		unstatted:  map[string]error{},
		policy:     answerPolicy{conflicts: map[conflictKinds]model.JobAnswer{}},
	}
	var err error
	if t.sourceReal, err = s.fs.EvalSymlinks(t.sourceRoot); err != nil {
		return err
	}
	if t.destReal, err = s.fs.EvalSymlinks(t.destRoot); err != nil {
		return err
	}
	// A move acts on a link itself; a copy's source is already resolved.
	stat := s.fs.Stat
	if t.move {
		stat = s.fs.Lstat
	}
	info, err := stat(source)
	if err != nil {
		return err
	}
	t.rootInfo = info
	if source != target && pathWithinRoot(source, target) {
		return errIntoItself
	}
	t.counter = s.byteProgress(job, t.size(source, info))
	if !t.move {
		if err := t.loadTree(); err != nil {
			return err
		}
		if err := t.checkSpace(target); err != nil {
			return err
		}
	}
	ok, err := t.attempt(source, t.counter.total, func() error { return s.fs.MkdirAll(t.destDir, 0o755) }, target)
	if ok {
		err = t.put(source, info, target)
	}
	if s.changes != nil && len(t.moved) > 0 {
		s.changes.MovedBatch(t.moved)
	}
	s.updateJobIf(job, func(job *model.Job) bool {
		job.Skipped = t.skipped
		return true
	})
	return err
}

// loadTree reads the item's folder tree once and sets the job's size.
func (t *askingTransfer) loadTree() error {
	if t.treeLoaded || !t.rootInfo.IsDir() {
		return nil
	}
	t.treeLoaded = true
	return t.read(t.root)
}

// read adds the tree below folder to the loaded tree and its bytes to the
// job's size. A folder that cannot be listed goes to unreadable, and an entry
// whose metadata cannot be read to unstatted, instead of failing the job. A
// failed read adds nothing, so a retry does not list entries twice.
func (t *askingTransfer) read(folder string) error {
	// A question may have waited long enough for the folder to become a link.
	if err := t.confirmSourceFolder(folder); err != nil {
		return err
	}
	children := map[string][]WalkEntry{}
	sizes := map[string]int64{}
	unreadable, unstatted := map[string]error{}, map[string]error{}
	var bytes int64
	// Links are entries; the walker never descends through them.
	options := WalkOptions{
		IncludeHidden: true, LoadMetadata: true, IncludeSymlinks: true,
		UnreadableFolder: func(path string, err error) { unreadable[path] = err },
		UnreadableEntry: func(path string, err error) {
			parent := filepath.Dir(path)
			children[parent] = append(children[parent], WalkEntry{Path: path})
			unstatted[path] = err
		},
	}
	err := t.s.walker.Walk(t.ctx, folder, options, func(entry WalkEntry) error {
		parent := filepath.Dir(entry.Path)
		children[parent] = append(children[parent], entry)
		if !entry.Metadata.Mode().IsRegular() {
			return nil
		}
		bytes += entry.Metadata.Size()
		for dir := parent; ; dir = filepath.Dir(dir) {
			sizes[dir] += entry.Metadata.Size()
			if dir == t.root || dir == filepath.Dir(dir) {
				break
			}
		}
		return nil
	})
	if err != nil {
		return err
	}
	for parent, entries := range children {
		t.children[parent] = append(t.children[parent], entries...)
	}
	for dir, size := range sizes {
		t.sizes[dir] += size
	}
	maps.Copy(t.unreadable, unreadable)
	maps.Copy(t.unstatted, unstatted)
	t.grow(bytes)
	return nil
}

// grow adds bytes found after the job started to its size.
func (t *askingTransfer) grow(bytes int64) {
	t.counter.total += bytes
	t.s.updateJobIf(t.job, func(job *model.Job) bool {
		job.BytesTotal = t.counter.total
		return true
	})
}

// restat reads the metadata of an entry the walk could not, until it works
// (true) or the user skips the entry (false with nil). A folder's tree is
// read then.
func (t *askingTransfer) restat(entry string) (fs.FileInfo, bool, error) {
	var info fs.FileInfo
	ok, err := t.attempt(entry, 0, func() error {
		var err error
		if info, err = t.s.fs.Lstat(entry); err != nil {
			return err
		}
		switch {
		case info.IsDir():
			return t.read(entry)
		case info.Mode().IsRegular():
			t.grow(info.Size())
		}
		return nil
	}, entry)
	delete(t.unstatted, entry)
	return info, ok, err
}

// size is the bytes an item brings: a file's size, or its folder's files.
func (t *askingTransfer) size(source string, info fs.FileInfo) int64 {
	if info.IsDir() {
		return t.sizes[source]
	}
	if info.Mode().IsRegular() {
		return info.Size()
	}
	return 0
}

// put places source at target, asking first if the name is taken.
func (t *askingTransfer) put(source string, info fs.FileInfo, target string) error {
	bytes := t.size(source, info)
	for {
		if err := t.ctx.Err(); err != nil {
			return err
		}
		var existing fs.FileInfo
		err := t.confirm(target)
		if err == nil {
			existing, err = t.s.fs.Lstat(target)
		}
		if errors.Is(err, fs.ErrNotExist) {
			_, err = t.place(source, info, target)
			if errors.Is(err, errTaken) {
				continue
			}
			return err
		}
		// The item itself, perhaps by another path such as an overlapping mount.
		itself := err == nil && (source == target || filesystem.SameFile(info, existing))
		var answer model.JobAnswer
		switch {
		case err != nil:
		case itself && t.move:
			// Moved to where it already is: nothing to do.
			t.counter.add(bytes)
			return nil
		case itself:
			// A copy pasted beside its original is named without asking.
			answer = model.AnswerRename
		default:
			answer, err = t.conflict(source, info, target, existing)
		}
		if err == nil && answer == model.AnswerRename {
			var candidate string
			if candidate, err = t.freeName(target, "copy"); err == nil {
				target = candidate
				continue
			}
		}
		if err != nil {
			if t.stopped(err) {
				return err
			}
			retry, err := t.failed(source, bytes, err)
			if err != nil || !retry {
				return err
			}
			continue
		}
		switch answer {
		case model.AnswerSkip:
			t.skip(bytes)
			return nil
		case model.AnswerReplace:
			if err := t.replace(source, info, target, existing); !errors.Is(err, errTaken) {
				return err
			}
		case model.AnswerMerge:
			return t.fill(source, target)
		default:
			return fmt.Errorf("unexpected answer %q", answer)
		}
	}
}

// stopped reports whether err ends the job rather than one item.
func (t *askingTransfer) stopped(err error) bool {
	return t.ctx.Err() != nil || errors.Is(err, context.Canceled) || errors.Is(err, errNoAnswer) || errors.Is(err, errStopping)
}

// conflict asks how to handle target, which exists and is not the item:
// Skip, Rename, Replace or Merge. A remembered answer that fits is not asked.
func (t *askingTransfer) conflict(source string, info fs.FileInfo, target string, existing fs.FileInfo) (model.JobAnswer, error) {
	kinds := conflictKinds{existingDir: existing.IsDir(), incomingDir: info.IsDir()}
	renameTo, err := t.freeName(target, "copy")
	if err != nil {
		return "", err
	}
	question := model.ConflictQuestion{
		Name:     filepath.Base(target),
		Parent:   t.virtualDest(filepath.Dir(target)),
		Existing: side(existing),
		Incoming: side(info),
		RenameTo: filepath.Base(renameTo),
		CanMerge: kinds.existingDir && kinds.incomingDir,
		// Replacing a folder that holds the item would delete the item.
		CanReplace: !t.holdsItem(source, target, existing),
	}
	if remembered, ok := t.policy.conflicts[kinds]; ok && question.Accepts(remembered) {
		return remembered, nil
	}
	reply, err := t.s.ask(t.ctx, t.job, t.run, question)
	if err != nil {
		return "", err
	}
	if reply.ApplyToRest {
		t.policy.conflicts[kinds] = reply.Answer
	}
	return reply.Answer, nil
}

func side(info fs.FileInfo) model.EntrySide {
	return model.EntrySide{IsDir: info.IsDir(), Size: info.Size(), Modified: info.ModTime()}
}

// holdsItem reports whether target, which exists, is the source or one of its
// folders. It compares file identity too, so a folder that reaches the item
// through another path, such as a bind mount, counts.
func (t *askingTransfer) holdsItem(source, target string, existing fs.FileInfo) bool {
	if pathWithinRoot(target, source) {
		return true
	}
	if !existing.IsDir() {
		return false
	}
	for folder := filepath.Dir(source); ; folder = filepath.Dir(folder) {
		info, err := t.s.fs.Stat(folder)
		if err != nil || filesystem.SameFile(info, existing) {
			// A folder it cannot check may hold the item.
			return true
		}
		if folder == filepath.Dir(folder) {
			return false
		}
	}
}

// Recheck every operation: a folder can be replaced even between two siblings.
func (t *askingTransfer) confirm(paths ...string) error {
	for _, path := range paths {
		folder := filepath.Dir(path)
		root := t.destReal
		if !pathWithinRoot(root, folder) {
			root = t.sourceReal
		}
		if err := t.resolvesToItself(root, folder); err != nil {
			return err
		}
	}
	return nil
}

// confirmSourceFolder checks that folder itself, before it is listed, is
// still a real folder inside the source mount rather than a link.
func (t *askingTransfer) confirmSourceFolder(folder string) error {
	info, err := t.s.fs.Lstat(folder)
	if err != nil {
		return err
	}
	if !info.IsDir() {
		return errFolderChanged
	}
	return t.resolvesToItself(t.sourceReal, folder)
}

// resolvesToItself checks that no link on folder's path leads elsewhere, and
// that folder is inside root.
func (t *askingTransfer) resolvesToItself(root, folder string) error {
	resolved, err := resolveWritablePathWithinMount(t.s.fs, &model.MountPoint{Path: root}, folder)
	if err != nil {
		return err
	}
	if resolved != folder {
		return errFolderChanged
	}
	return nil
}

// freeName returns "name (label N).ext" beside target, the first one not taken.
func (t *askingTransfer) freeName(target, label string) (string, error) {
	name := filepath.Base(target)
	stem, extension := name, ""
	if dot := strings.LastIndex(name, "."); dot > 0 && dot < len(name)-1 {
		stem, extension = name[:dot], name[dot:]
	}
	for number := 1; number <= 10_000; number++ {
		candidate := filepath.Join(filepath.Dir(target), fmt.Sprintf("%s (%s %d)%s", stem, label, number, extension))
		if _, err := t.s.fs.Lstat(candidate); errors.Is(err, fs.ErrNotExist) {
			if err := t.s.mounts.requireWritablePath(candidate, true); err != nil {
				return "", err
			}
			return candidate, nil
		} else if err != nil {
			return "", err
		}
	}
	return "", fmt.Errorf("no free name for %q", name)
}

// hiddenSibling names a hidden entry beside target for a step of a replace.
func hiddenSibling(target, purpose string) string {
	return filepath.Join(filepath.Dir(target), ".boxbox-"+purpose+"-"+rand.Text())
}

// replace puts the item where existing, the entry the user was asked about,
// is. The existing entry stays until the item is in place, so a failed or
// cancelled replace keeps it.
func (t *askingTransfer) replace(source string, info fs.FileInfo, target string, existing fs.FileInfo) error {
	changed := false
	ok, err := t.attempt(source, t.size(source, info), func() error {
		// The entry may have changed while the question waited.
		current, err := t.s.fs.Lstat(target)
		switch {
		case errors.Is(err, fs.ErrNotExist):
			changed = true
			return nil
		case err != nil:
			return err
		case t.holdsItem(source, target, current):
			return errIntoItself
		}
		changed = current.IsDir() != existing.IsDir()
		if t.move && !changed {
			// Refused before the old entry is set aside.
			return requireLinkWithinMountAt(t.s.fs, source, t.destRoot, target)
		}
		return nil
	}, source, target)
	if !ok {
		return err
	}
	if changed {
		// put looks again and asks about what is there now.
		return errTaken
	}
	// A moved link is checked again in place, which can fail after a rename
	// over the old entry, so the old entry waits aside until the check passes.
	if info.IsDir() || existing.IsDir() || t.move && info.Mode()&fs.ModeSymlink != 0 {
		return t.replaceAside(source, info, target)
	}
	return t.replaceOver(source, info, target)
}

// replaceOver puts a file or link over the file or link at target with one
// rename: a move renames the file itself, a copy a hidden sibling it wrote.
func (t *askingTransfer) replaceOver(source string, info fs.FileInfo, target string) error {
	fsys := t.s.fs
	if t.move {
		outcome, err := t.renameMove(source, info, target, func() error { return fsys.Rename(source, target) })
		if outcome != renameCrosses {
			return err
		}
	}
	temp := hiddenSibling(target, "incoming")
	write := t.entryStep(source, info, temp)
	ok, err := t.attempt(source, t.size(source, info), func() error {
		if err := write(); err != nil {
			return err
		}
		if err := t.confirm(target); err != nil {
			return err
		}
		if err := fsys.Rename(temp, target); err != nil {
			_ = fsys.Remove(temp)
			return err
		}
		return nil
	}, target)
	if !ok || !t.move {
		return err
	}
	if err := t.removeSource(source, info); err != nil {
		return err
	}
	t.recordMoved(source, target)
	return nil
}

// replaceAside moves the existing entry to a hidden name, puts the item at
// target, and only then removes the old entry. When the item does not
// arrive, the old entry goes back.
func (t *askingTransfer) replaceAside(source string, info fs.FileInfo, target string) error {
	fsys := t.s.fs
	aside := hiddenSibling(target, "replacing")
	ok, err := t.attempt(source, t.size(source, info), func() error { return fsys.RenameNoReplace(target, aside) }, target)
	if !ok {
		return err
	}
	removed := t.sourcesRemoved
	placed, err := t.place(source, info, target)
	if placed != nil && (err == nil || t.sourcesRemoved != removed) {
		// Items a stopped move already took from the source live only at
		// target now, so the move keeps them and the replace completes.
		_, removeErr := t.attempt(source, 0, func() error { return fsys.RemoveAll(aside) }, aside)
		if err != nil {
			return err
		}
		return removeErr
	}
	if placed != nil {
		// A stopped copy made its partial item with exclusive creates.
		removeErr := t.confirm(target)
		if removeErr == nil {
			current, statErr := fsys.Lstat(target)
			if statErr == nil && filesystem.SameFile(placed, current) {
				removeErr = fsys.RemoveAll(target)
			} else if !errors.Is(statErr, fs.ErrNotExist) {
				removeErr = statErr
			}
		}
		if removeErr != nil {
			return fmt.Errorf("the replaced item is kept as %s: %w", t.virtualDest(aside), errors.Join(err, removeErr))
		}
	}
	if restoreErr := t.restore(aside, target); restoreErr != nil {
		return restoreErr
	}
	return err
}

// restore puts the entry a replace set aside back at target. When another
// writer took target meanwhile, the entry gets a free name the user can see.
func (t *askingTransfer) restore(aside, target string) error {
	fsys := t.s.fs
	err := t.confirm(target)
	if err == nil {
		err = fsys.RenameNoReplace(aside, target)
	}
	if err == nil {
		return nil
	}
	if errors.Is(err, fs.ErrExist) {
		kept, nameErr := t.freeName(target, "old")
		if nameErr == nil {
			nameErr = fsys.RenameNoReplace(aside, kept)
		}
		if nameErr == nil {
			return fmt.Errorf("%s was taken during the transfer, so the replaced item is kept as %s", t.virtualDest(target), t.virtualDest(kept))
		}
	}
	return fmt.Errorf("the replaced item is kept as %s: %w", t.virtualDest(aside), err)
}

// renameOutcome is how a move's rename went.
type renameOutcome int

const (
	renameDone renameOutcome = iota
	// renameLeft: the user skipped the item, or the job stopped.
	renameLeft
	// renameCrosses: the rename would cross filesystems, so the caller copies.
	renameCrosses
)

// place puts source at target, which was free, and returns its identity.
// It returns errTaken when another writer takes target first.
func (t *askingTransfer) place(source string, info fs.FileInfo, target string) (fs.FileInfo, error) {
	if t.move {
		outcome, err := t.renameMove(source, info, target, func() error { return t.s.fs.RenameNoReplace(source, target) })
		if outcome != renameCrosses {
			if outcome == renameDone {
				return info, err
			}
			return nil, err
		}
	}
	return t.write(source, info, target)
}

// renameMove moves the item to target with rename. When the rename would
// cross filesystems, it checks space first and leaves the copy to the caller.
func (t *askingTransfer) renameMove(source string, info fs.FileInfo, target string, rename func() error) (renameOutcome, error) {
	crosses := false
	fsys := t.s.fs
	ok, err := t.attempt(source, t.size(source, info), func() error {
		// Checked before as well as after, so a refused link never replaces anything.
		if err := requireLinkWithinMountAt(fsys, source, t.destRoot, target); err != nil {
			return err
		}
		err := rename()
		if errors.Is(err, syscall.EXDEV) {
			crosses = true
			return nil
		}
		if err != nil {
			return err
		}
		// A relative link means something else at its new place.
		if err := requireLinkWithinMountAt(fsys, target, t.destRoot, target); err != nil {
			return errors.Join(err, fsys.RenameNoReplace(target, source))
		}
		return nil
	}, source, target)
	if !ok {
		return renameLeft, err
	}
	if !crosses {
		t.sourcesRemoved++
		t.recordMoved(source, target)
		t.counter.add(t.size(source, info))
		return renameDone, nil
	}
	if !t.spaceChecked {
		t.spaceChecked = true
		if err := t.loadTree(); err != nil {
			return renameLeft, err
		}
		if err := t.checkSpace(target); err != nil {
			return renameLeft, err
		}
	}
	return renameCrosses, nil
}

// write copies source to target, which was free, and returns its identity.
// A move then removes source.
func (t *askingTransfer) write(source string, info fs.FileInfo, target string) (fs.FileInfo, error) {
	fsys := t.s.fs
	if info.IsDir() {
		// The folder takes its items while the owner can write to it, and
		// gets the source's mode after them, so a read-only folder copies.
		ok, err := t.attempt(source, t.size(source, info), func() error { return fsys.Mkdir(target, info.Mode().Perm()|0o700) }, target)
		if !ok {
			return nil, err
		}
		created, err := fsys.Lstat(target)
		if err != nil {
			return nil, err
		}
		if err := t.fill(source, target); err != nil {
			return created, err
		}
		_, err = t.attempt(source, 0, func() error {
			if err := t.resolvesToItself(t.destReal, target); err != nil {
				return err
			}
			dir, err := fsys.Open(target)
			if err != nil {
				return err
			}
			defer dir.Close()
			if err := verifyOpenFileWithinRoot(fsys, t.destReal, dir); err != nil {
				return err
			}
			current, err := dir.Stat()
			if err != nil {
				return err
			}
			if !filesystem.SameFile(created, current) {
				return errFolderChanged
			}
			return fsys.ChmodFile(dir, info.Mode().Perm())
		}, target)
		return created, err
	}
	ok, err := t.attempt(source, t.size(source, info), t.entryStep(source, info, target), target)
	if !ok {
		return nil, err
	}
	created, err := fsys.Lstat(target)
	if err != nil || !t.move {
		return created, err
	}
	if err := t.removeSource(source, info); err != nil {
		return created, err
	}
	t.recordMoved(source, target)
	return created, nil
}

// entryStep writes the file or link source at target, which must be free.
func (t *askingTransfer) entryStep(source string, info fs.FileInfo, target string) func() error {
	fsys := t.s.fs
	switch mode := info.Mode(); {
	case mode&fs.ModeSymlink != 0:
		return func() error {
			link, err := fsys.Readlink(source)
			if err != nil {
				return err
			}
			return fsys.Symlink(link, target)
		}
	case mode.IsRegular():
		return func() error { return t.s.copyFile(t.ctx, source, target, t.sourceRoot, t.counter.add) }
	}
	return func() error { return errSpecialEntry }
}

// removeSource ends a move that copied the item.
func (t *askingTransfer) removeSource(source string, copied fs.FileInfo) error {
	ok, err := t.attempt(source, 0, func() error {
		current, err := t.s.fs.Lstat(source)
		if err != nil {
			return err
		}
		if !filesystem.SameFile(current, copied) || current.Size() != copied.Size() || !current.ModTime().Equal(copied.ModTime()) {
			return errors.New("source changed during the move")
		}
		return t.s.fs.Remove(source)
	}, source)
	if ok {
		t.sourcesRemoved++
	}
	return err
}

// fill puts each item of the source folder into target, a folder, asking
// where names meet. A moved folder goes once it is empty; a skipped item keeps it.
func (t *askingTransfer) fill(source, target string) error {
	if err := t.loadTree(); err != nil {
		return err
	}
	if _, unreadable := t.unreadable[source]; unreadable {
		ok, err := t.attempt(source, 0, func() error {
			// Each try lists the folder again, and read first confirms it.
			delete(t.unreadable, source)
			if err := t.read(source); err != nil {
				return err
			}
			return t.unreadable[source]
		}, source, target)
		if !ok {
			return err
		}
	}
	for _, child := range t.children[source] {
		info := child.Metadata
		if _, unstatted := t.unstatted[child.Path]; unstatted {
			var ok bool
			var err error
			if info, ok, err = t.restat(child.Path); !ok {
				if err != nil {
					return err
				}
				continue
			}
		}
		if err := t.put(child.Path, info, filepath.Join(target, filepath.Base(child.Path))); err != nil {
			return err
		}
	}
	// A finished folder's part of the tree is not read again.
	delete(t.children, source)
	delete(t.sizes, source)
	if !t.move {
		return nil
	}
	_, err := t.attempt(source, 0, func() error {
		if err := t.confirmSourceFolder(source); err != nil {
			return err
		}
		left, _, err := t.s.fs.ReadDirLimit(source, 1)
		if err != nil || len(left) > 0 {
			return err
		}
		err = t.s.fs.RemoveEmptyDirectory(source)
		if errors.Is(err, fs.ErrExist) {
			// Something arrived since the check; it keeps the folder.
			return nil
		}
		return err
	}, source)
	return err
}

// checkSpace asks before writing more bytes than the destination has free.
// Unknown free space does not ask.
func (t *askingTransfer) checkSpace(target string) error {
	needed := t.counter.total - t.counter.done
	if needed <= 0 {
		return nil
	}
	free, known := t.freeSpace(filepath.Dir(target))
	if !known || uint64(needed) <= free {
		return nil
	}
	_, err := t.s.ask(t.ctx, t.job, t.run, model.NoSpaceQuestion{Needed: uint64(needed), Free: free})
	return err
}

// freeSpace reads the nearest existing folder at or above dir in the mount.
func (t *askingTransfer) freeSpace(dir string) (uint64, bool) {
	for {
		free, err := t.s.fs.FreeSpace(dir)
		if err == nil {
			return free, true
		}
		parent := filepath.Dir(dir)
		if !errors.Is(err, fs.ErrNotExist) || dir == filepath.Clean(t.destRoot) || parent == dir {
			return 0, false
		}
		dir = parent
	}
}

// attempt runs step until it works (true), the user skips the item (false
// with nil), or the job stops (false with the reason). Each try first
// confirms the folders of the paths step touches. A taken name returns
// errTaken without asking, so the caller asks about the conflict.
func (t *askingTransfer) attempt(item string, bytes int64, step func() error, touches ...string) (bool, error) {
	// Bytes a failed try counted are counted again by a retry, or once in
	// full by a skip.
	start := t.counter.done
	for {
		err := t.confirm(touches...)
		if err == nil {
			err = step()
		}
		if err == nil {
			return true, nil
		}
		t.counter.done = start
		if stop := t.ctx.Err(); stop != nil {
			return false, stop
		}
		if errors.Is(err, fs.ErrExist) {
			return false, errTaken
		}
		retry, err := t.failed(item, bytes, err)
		if err != nil || !retry {
			return false, err
		}
	}
}

// failed asks whether to retry or skip a step that failed with cause.
func (t *askingTransfer) failed(item string, bytes int64, cause error) (bool, error) {
	if t.policy.skipFailures {
		t.skip(bytes)
		return false, nil
	}
	reply, err := t.s.ask(t.ctx, t.job, t.run, model.FailedQuestion{Path: t.virtualSource(item), Error: questionError(cause)})
	if err != nil {
		return false, err
	}
	if reply.Answer == model.AnswerRetry {
		return true, nil
	}
	if reply.ApplyToRest {
		t.policy.skipFailures = true
	}
	t.skip(bytes)
	return false, nil
}

// skip leaves an item out; its bytes still count toward progress.
func (t *askingTransfer) skip(bytes int64) {
	t.skipped++
	t.counter.add(bytes)
}

// questionError leaves out the real path a filesystem error names; the
// question names the item by its virtual path.
func questionError(err error) string {
	var pathErr *fs.PathError
	var linkErr *os.LinkError
	switch {
	case errors.As(err, &pathErr):
		return jobFailure(pathErr.Err)
	case errors.As(err, &linkErr):
		return jobFailure(linkErr.Err)
	}
	return jobFailure(err)
}

func (t *askingTransfer) virtualSource(real string) string {
	return virtualPath(t.sourceDir, t.sourceVirtualDir, real)
}

func (t *askingTransfer) virtualDest(real string) string {
	return virtualPath(t.destDir, t.destVirtualDir, real)
}

// virtualPath maps real, at or below the real folder dir, to its virtual path.
func virtualPath(dir, virtualDir, real string) string {
	relative, err := filepath.Rel(dir, real)
	if err != nil || startsWithParent(relative) {
		return filepath.Base(real)
	}
	return path.Join(virtualDir, filepath.ToSlash(relative))
}
