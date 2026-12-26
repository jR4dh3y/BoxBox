package service

import (
	"archive/zip"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"io/fs"
	"path"
	"path/filepath"
	"sort"
	"strconv"
	"strings"
	"unicode/utf8"

	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

const maxArchiveEntries = 100_000

var archivePathReplacer = strings.NewReplacer("%", "%25", "\\", "%5C", ":", "%3A")

// archiveSource is one item at the top of an archive: a real path that
// mounts.resolve has confined, the mount root it must stay inside, and the
// name its entry takes.
type archiveSource struct {
	path     string
	boundary string
	name     string
}

type archiveEntry struct {
	path         string
	relativePath string
	// root is the folder an opened file must still be inside.
	root        string
	archiveName string
	info        fs.FileInfo
}

// archivePlan is a validated, bounded list of ZIP entries. Folders and regular
// files are kept; symlinks below a source are left out, never followed.
type archivePlan struct {
	fs      filesystem.FS
	entries []archiveEntry
	temps   *ArchiveTemps
}

// DirectoryArchive is a validated, bounded ZIP plan for a directory.
type DirectoryArchive struct {
	Name string
	plan *archivePlan
}

// prepareDirectoryArchive leaves out the archives compress jobs are still writing.
func prepareDirectoryArchive(ctx context.Context, fsys filesystem.FS, root, boundary string, temps *ArchiveTemps) (*DirectoryArchive, error) {
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	root, err := fsys.EvalSymlinks(root)
	if err != nil {
		return nil, err
	}
	boundary, err = fsys.EvalSymlinks(boundary)
	if err != nil {
		return nil, err
	}
	if !pathWithinRoot(boundary, root) {
		return nil, ErrPermissionDenied
	}
	rootInfo, err := fsys.Stat(root)
	if err != nil {
		return nil, err
	}
	if !rootInfo.IsDir() {
		return nil, ErrNotDirectory
	}
	plan, err := planArchive(ctx, fsys, []archiveSource{{path: root, boundary: boundary, name: rootInfo.Name()}}, temps)
	if err != nil {
		return nil, err
	}
	return &DirectoryArchive{Name: safeArchiveName(rootInfo.Name()), plan: plan}, nil
}

// planArchive puts each source at the top of the archive under its own name.
// The entry cap counts every source together. temps may be nil.
func planArchive(ctx context.Context, fsys filesystem.FS, sources []archiveSource, temps *ArchiveTemps) (*archivePlan, error) {
	plan := &archivePlan{fs: fsys, temps: temps}
	allocator := newArchiveNameAllocator()
	for _, source := range sources {
		if err := ctx.Err(); err != nil {
			return nil, err
		}
		root, err := fsys.EvalSymlinks(source.path)
		if err != nil {
			return nil, err
		}
		boundary, err := fsys.EvalSymlinks(source.boundary)
		if err != nil {
			return nil, err
		}
		if !pathWithinRoot(boundary, root) {
			return nil, ErrPermissionDenied
		}
		info, err := fsys.Stat(root)
		if err != nil {
			return nil, err
		}
		if temps.live(root, info) {
			return nil, ErrArchiveUnfinished
		}
		if len(plan.entries) >= maxArchiveEntries {
			return nil, ErrDirectoryTooLarge
		}
		top := allocator.top(source.name)
		switch {
		case info.Mode().IsRegular():
			plan.entries = append(plan.entries, archiveEntry{path: root, root: boundary, archiveName: top, info: info})
		case info.IsDir():
			plan.entries = append(plan.entries, archiveEntry{path: root, root: root, archiveName: top + "/", info: info})
			if err := plan.addFolder(ctx, allocator, root, top); err != nil {
				return nil, err
			}
		default:
			return nil, ErrNotFile
		}
	}
	return plan, nil
}

func (p *archivePlan) addFolder(ctx context.Context, allocator *archiveNameAllocator, root, top string) error {
	remaining := maxArchiveEntries - len(p.entries)
	if remaining <= 0 {
		return ErrDirectoryTooLarge
	}
	var children []archiveEntry
	err := NewWalker(p.fs).Walk(ctx, root, WalkOptions{
		IncludeHidden: true,
		MaxEntries:    remaining,
		LoadMetadata:  true,
	}, func(entry WalkEntry) error {
		if !pathWithinRoot(root, entry.Path) {
			return ErrPermissionDenied
		}
		if IsTrashReservedPath(entry.Path) || IsTrashReservedPath(entry.RelativePath) {
			if entry.Metadata != nil && entry.Metadata.IsDir() {
				return fs.SkipDir
			}
			return nil
		}
		if p.temps.live(entry.Path, entry.Metadata) {
			return nil
		}
		resolved, err := p.fs.EvalSymlinks(entry.Path)
		if err != nil {
			return err
		}
		if !pathWithinRoot(root, resolved) {
			return ErrPermissionDenied
		}
		if entry.Metadata.IsDir() || entry.Metadata.Mode().IsRegular() {
			children = append(children, archiveEntry{path: entry.Path, relativePath: entry.RelativePath, root: root, info: entry.Metadata})
		}
		return nil
	})
	if err != nil {
		return err
	}
	sort.Slice(children, func(i, j int) bool {
		return children[i].relativePath < children[j].relativePath
	})
	for i := range children {
		name, err := allocator.entryPath(top, children[i].relativePath, children[i].info.IsDir())
		if err != nil {
			return err
		}
		children[i].archiveName = name
	}
	p.entries = append(p.entries, children...)
	return nil
}

// fileBytes is the size of every file the plan reads.
func (p *archivePlan) fileBytes() int64 {
	var total int64
	for _, entry := range p.entries {
		if entry.info.Mode().IsRegular() {
			total += entry.info.Size()
		}
	}
	return total
}

type archiveNameAllocator struct {
	children map[string]map[string]string
	used     map[string]map[string]struct{}
}

func newArchiveNameAllocator() *archiveNameAllocator {
	return &archiveNameAllocator{
		children: make(map[string]map[string]string),
		used:     make(map[string]map[string]struct{}),
	}
}

func (a *archiveNameAllocator) entryPath(root, relative string, directory bool) (string, error) {
	relative = filepath.ToSlash(relative)
	if path.IsAbs(relative) {
		return "", ErrPermissionDenied
	}
	cleaned := path.Clean(relative)
	if cleaned == "." || cleaned == ".." || strings.HasPrefix(cleaned, "../") {
		return "", ErrPermissionDenied
	}
	components := strings.Split(cleaned, "/")
	parent := root
	output := make([]string, len(components))
	for i, component := range components {
		if component == "" || component == "." || component == ".." {
			return "", ErrPermissionDenied
		}
		output[i] = a.component(parent, component)
		parent = path.Join(parent, output[i])
	}
	name := path.Join(root, strings.Join(output, "/"))
	if directory {
		name += "/"
	}
	return name, nil
}

// top names a source at the top of the archive. Sources from different folders
// may share a name, and each needs its own entry.
func (a *archiveNameAllocator) top(source string) string {
	delete(a.children[""], source)
	return a.component("", source)
}

func (a *archiveNameAllocator) component(parent, source string) string {
	if _, ok := a.children[parent]; !ok {
		a.children[parent] = make(map[string]string)
		a.used[parent] = make(map[string]struct{})
	}
	if output, ok := a.children[parent][source]; ok {
		return output
	}

	output := sanitizeArchiveComponent(source)
	if output == "" {
		output = "%00"
	}
	key := archiveNameKey(output)
	if _, exists := a.used[parent][key]; exists {
		output = disambiguateArchiveComponent(output, source, a.used[parent])
		key = archiveNameKey(output)
	}
	a.children[parent][source] = output
	a.used[parent][key] = struct{}{}
	return output
}

func disambiguateArchiveComponent(base, source string, used map[string]struct{}) string {
	hash := sha256.Sum256([]byte(source))
	suffix := "~" + hex.EncodeToString(hash[:6])
	for index := 0; ; index++ {
		candidateSuffix := suffix
		if index > 0 {
			candidateSuffix += "-" + strconv.Itoa(index)
		}
		prefix := truncateArchiveComponent(base, 240-len(candidateSuffix))
		candidate := prefix + candidateSuffix
		if _, exists := used[archiveNameKey(candidate)]; !exists {
			return candidate
		}
	}
}

func truncateArchiveComponent(name string, maxBytes int) string {
	if len(name) <= maxBytes {
		return name
	}
	name = name[:maxBytes]
	for !utf8.ValidString(name) {
		name = name[:len(name)-1]
	}
	return name
}

func archiveNameKey(name string) string {
	return strings.ToLower(strings.TrimRight(name, " ."))
}

func sanitizeArchiveComponent(name string) string {
	name = archivePathReplacer.Replace(name)
	trimmedEnd := len(name)
	for trimmedEnd > 0 && (name[trimmedEnd-1] == '.' || name[trimmedEnd-1] == ' ') {
		trimmedEnd--
	}
	reserved := isWindowsReservedArchiveName(name)
	var output strings.Builder
	for i := 0; i < len(name); i++ {
		value := name[i]
		invalid := value < 0x20 || value == 0x7f || strings.ContainsRune(`<>"|?*`, rune(value))
		trailing := i >= trimmedEnd && (value == '.' || value == ' ')
		if (reserved && i == 0) || invalid || trailing {
			output.WriteByte('%')
			output.WriteByte("0123456789ABCDEF"[value>>4])
			output.WriteByte("0123456789ABCDEF"[value&0x0f])
		} else {
			output.WriteByte(value)
		}
	}
	return output.String()
}

func isWindowsReservedArchiveName(name string) bool {
	stem := strings.ToLower(strings.SplitN(strings.TrimRight(name, " ."), ".", 2)[0])
	switch stem {
	case "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9":
		return true
	default:
		return false
	}
}

// WriteTo streams a ZIP after its traversal and path boundaries have been checked.
func (a *DirectoryArchive) WriteTo(ctx context.Context, destination io.Writer) error {
	if a == nil || a.plan == nil {
		return ErrInvalidOperation
	}
	return a.plan.write(ctx, destination, nil)
}

// write streams the planned entries; onRead, when set, hears of each chunk of
// file content read.
func (p *archivePlan) write(ctx context.Context, destination io.Writer, onRead func(int64)) error {
	zipWriter := zip.NewWriter(destination)
	var writeErr error
	for _, entry := range p.entries {
		if writeErr = ctx.Err(); writeErr != nil {
			break
		}
		header := &zip.FileHeader{Name: entry.archiveName, Modified: entry.info.ModTime()}
		if entry.info.IsDir() {
			header.Method = zip.Store
			header.SetMode(fs.ModeDir | entry.info.Mode().Perm())
			if _, writeErr = zipWriter.CreateHeader(header); writeErr != nil {
				break
			}
			continue
		}
		if writeErr = p.writeFile(ctx, zipWriter, entry, header, onRead); writeErr != nil {
			break
		}
	}
	return errors.Join(writeErr, zipWriter.Close())
}

func (p *archivePlan) writeFile(ctx context.Context, zipWriter *zip.Writer, entry archiveEntry, header *zip.FileHeader, onRead func(int64)) error {
	file, err := p.fs.Open(entry.path)
	if err != nil {
		return err
	}
	if err = errors.Join(verifyOpenFileWithinRoot(p.fs, entry.root, file), p.temps.refuseOpen(file, entry.path)); err != nil {
		_ = file.Close()
		return err
	}
	fileInfo, err := file.Stat()
	if err != nil || !fileInfo.Mode().IsRegular() {
		_ = file.Close()
		if err != nil {
			return err
		}
		return ErrNotFile
	}
	header.Method = zip.Deflate
	header.SetMode(fileInfo.Mode())
	fileWriter, err := zipWriter.CreateHeader(header)
	if err == nil {
		_, err = io.Copy(fileWriter, archiveContextReader{ctx: ctx, reader: file, onRead: onRead})
	}
	return errors.Join(err, file.Close())
}

type archiveContextReader struct {
	ctx    context.Context
	reader io.Reader
	onRead func(int64)
}

func (r archiveContextReader) Read(buffer []byte) (int, error) {
	if err := r.ctx.Err(); err != nil {
		return 0, err
	}
	n, err := r.reader.Read(buffer)
	if n > 0 && r.onRead != nil {
		r.onRead(int64(n))
	}
	return n, err
}

func safeArchiveName(name string) string {
	name = strings.Trim(sanitizeArchivePath(name), "/")
	if name == "" || name == "." || name == ".." {
		return "folder"
	}
	return name
}

func sanitizeArchivePath(name string) string {
	return archivePathReplacer.Replace(name)
}
