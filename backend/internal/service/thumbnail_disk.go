package service

import (
	"container/list"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"sync"
	"time"

	"github.com/rs/zerolog/log"

	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// DefaultThumbnailDiskBytes bounds the thumbnails kept on disk.
const DefaultThumbnailDiskBytes = 2 << 30

// thumbnailDisk keeps rendered thumbnails in the data directory, named by the
// file's identity (device, inode, size and time) and the size asked for. A
// thumbnail is only served after the file was opened as the person asking,
// so one cache can serve every account; a moved file keeps its thumbnail.
type thumbnailDisk struct {
	dir string
	max int64

	mu      sync.Mutex
	entries map[string]*list.Element
	lru     *list.List
	bytes   int64
}

type diskEntry struct {
	name string
	size int64
}

func newThumbnailDisk(dir string, max int64) (*thumbnailDisk, error) {
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return nil, fmt.Errorf("thumbnail cache: %w", err)
	}
	d := &thumbnailDisk{dir: dir, max: max, entries: map[string]*list.Element{}, lru: list.New()}
	type found struct {
		name string
		size int64
		used time.Time
	}
	var files []found
	err := filepath.WalkDir(dir, func(path string, entry fs.DirEntry, err error) error {
		if err != nil || entry.IsDir() || !strings.HasSuffix(entry.Name(), ".jpg") {
			return nil
		}
		info, err := entry.Info()
		if err == nil {
			files = append(files, found{name: strings.TrimSuffix(entry.Name(), ".jpg"), size: info.Size(), used: info.ModTime()})
		}
		return nil
	})
	if err != nil {
		return nil, err
	}
	sort.Slice(files, func(i, j int) bool { return files[i].used.After(files[j].used) })
	for _, f := range files {
		d.entries[f.name] = d.lru.PushBack(diskEntry{name: f.name, size: f.size})
		d.bytes += f.size
	}
	d.mu.Lock()
	d.evict()
	d.mu.Unlock()
	return d, nil
}

// diskKey names a thumbnail by what the file is, not where it is.
func diskKey(id filesystem.FileID, size int64, modTime time.Time, width, height int) string {
	sum := sha256.Sum256(fmt.Appendf(nil, "%d:%d:%d:%d:%dx%d", id.Device, id.Inode, size, modTime.UnixNano(), width, height))
	return hex.EncodeToString(sum[:20])
}

func (d *thumbnailDisk) path(name string) string {
	return filepath.Join(d.dir, name[:2], name+".jpg")
}

func (d *thumbnailDisk) get(name string) ([]byte, bool) {
	d.mu.Lock()
	element, ok := d.entries[name]
	if ok {
		d.lru.MoveToFront(element)
	}
	d.mu.Unlock()
	if !ok {
		return nil, false
	}
	data, err := os.ReadFile(d.path(name))
	if err != nil {
		d.mu.Lock()
		d.drop(name)
		d.mu.Unlock()
		return nil, false
	}
	now := time.Now()
	_ = os.Chtimes(d.path(name), now, now)
	return data, true
}

func (d *thumbnailDisk) has(name string) bool {
	d.mu.Lock()
	defer d.mu.Unlock()
	_, ok := d.entries[name]
	return ok
}

func (d *thumbnailDisk) put(name string, data []byte) {
	path := d.path(name)
	if err := os.MkdirAll(filepath.Dir(path), 0o700); err != nil {
		return
	}
	temp := path + ".tmp"
	if err := os.WriteFile(temp, data, 0o600); err != nil {
		return
	}
	if err := os.Rename(temp, path); err != nil {
		_ = os.Remove(temp)
		return
	}
	d.mu.Lock()
	defer d.mu.Unlock()
	d.drop(name)
	d.entries[name] = d.lru.PushFront(diskEntry{name: name, size: int64(len(data))})
	d.bytes += int64(len(data))
	d.evict()
}

func (d *thumbnailDisk) drop(name string) {
	if element, ok := d.entries[name]; ok {
		d.bytes -= element.Value.(diskEntry).size
		d.lru.Remove(element)
		delete(d.entries, name)
	}
}

func (d *thumbnailDisk) evict() {
	for d.bytes > d.max && d.lru.Len() > 0 {
		oldest := d.lru.Back().Value.(diskEntry)
		d.drop(oldest.name)
		if err := os.Remove(d.path(oldest.name)); err != nil && !errors.Is(err, fs.ErrNotExist) {
			log.Debug().Err(err).Msg("Could not remove a cached thumbnail")
		}
	}
}

func (d *thumbnailDisk) size() int64 {
	d.mu.Lock()
	defer d.mu.Unlock()
	return d.bytes
}

// clear deletes every cached thumbnail.
func (d *thumbnailDisk) clear() {
	d.mu.Lock()
	defer d.mu.Unlock()
	for name := range d.entries {
		_ = os.Remove(d.path(name))
	}
	d.entries, d.lru, d.bytes = map[string]*list.Element{}, list.New(), 0
}

// openFileIdentity returns an open file's device and inode.
func openFileIdentity(file File) (filesystem.FileID, bool) {
	osFile, ok := file.(*os.File)
	if !ok {
		return filesystem.FileID{}, false
	}
	info, err := osFile.Stat()
	if err != nil {
		return filesystem.FileID{}, false
	}
	return filesystem.IDOf(info)
}
