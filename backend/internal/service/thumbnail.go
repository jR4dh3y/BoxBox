package service

import (
	"bytes"
	"container/list"
	"context"
	"crypto/sha256"
	"errors"
	"fmt"
	"sync"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

var (
	ErrThumbnailNotModified = errors.New("thumbnail not modified")
	ErrThumbnailTooLarge    = errors.New("thumbnail source exceeds resource limits")
	ErrThumbnailUnsupported = errors.New("thumbnail source is unsupported")
	ErrThumbnailUnavailable = errors.New("thumbnail renderer is unavailable")
)

const (
	maxThumbnailSourceBytes = 64 << 20
	// A separate shared memory budget accounts for high bit depth and scaling workspace.
	maxThumbnailSourcePixels = 32_000_000
	maxThumbnailDimension    = 8192
	maxThumbnailOutput       = 512
	maxConcurrentThumbnails  = 2
	// Link-preview crawlers want at least 600 px wide for a large card.
	maxShareThumbnailOutput      = 1200
	maxConcurrentShareThumbnails = 1
	maxThumbnailCacheEntries     = 128
	maxThumbnailCacheBytes       = 16 << 20
)

type Thumbnail struct {
	Content []byte
	ETag    string
}

type ThumbnailService interface {
	Render(context.Context, string, int, int, string) (*Thumbnail, error)
}

// A renderer receives a source already opened and confined by FileStreamer.
type ThumbnailRenderer func(context.Context, File, *model.FileInfo, int, int) ([]byte, error)

type thumbnailOpener func(context.Context, string) (File, *model.FileInfo, error)

// ThumbnailLimit bounds renders across every service that shares it, and
// holds the thumbnails kept on disk. NAS mode has a service per account, and
// decode memory is a server-wide budget.
type ThumbnailLimit struct {
	slots chan struct{}
	disk  *thumbnailDisk
}

func NewThumbnailLimit() *ThumbnailLimit {
	return &ThumbnailLimit{slots: make(chan struct{}, maxConcurrentThumbnails)}
}

// NewThumbnailLimitWithDisk also keeps rendered thumbnails in dir, up to maxBytes.
func NewThumbnailLimitWithDisk(dir string, maxBytes int64) (*ThumbnailLimit, error) {
	disk, err := newThumbnailDisk(dir, maxBytes)
	if err != nil {
		return nil, err
	}
	return &ThumbnailLimit{slots: make(chan struct{}, maxConcurrentThumbnails), disk: disk}, nil
}

type thumbnailService struct {
	open              thumbnailOpener
	slots             chan struct{}
	disk              *thumbnailDisk
	cache             *thumbnailCache
	render            ThumbnailRenderer
	maxOutput         int
	trustUncachedETag bool
}

// NewThumbnailService renders images, and with FFmpeg video, HEIC and AVIF.
func NewThumbnailService(files FileStreamer, limit *ThumbnailLimit) ThumbnailService {
	return NewThumbnailServiceWithRenderer(files, newMediaThumbnails().render, limit)
}

func NewThumbnailServiceWithRenderer(files FileStreamer, render ThumbnailRenderer, limit *ThumbnailLimit) ThumbnailService {
	return &thumbnailService{
		open:              files.OpenFile,
		slots:             limit.slots,
		disk:              limit.disk,
		cache:             newThumbnailCache(),
		render:            render,
		maxOutput:         maxThumbnailOutput,
		trustUncachedETag: true,
	}
}

// ShareThumbnailService renders public link previews with a separate request slot and cache.
type ShareThumbnailService struct {
	*thumbnailService
	video videoThumbnailer
}

func NewShareThumbnailService(shares ShareService) *ShareThumbnailService {
	s := &ShareThumbnailService{video: newVideoThumbnailer()}
	s.thumbnailService = &thumbnailService{
		open:      shares.OpenForRecipient,
		slots:     make(chan struct{}, maxConcurrentShareThumbnails),
		cache:     newThumbnailCache(),
		render:    s.renderFile,
		maxOutput: maxShareThumbnailOutput,
	}
	return s
}

// Supports reports whether a file name can use the thumbnail URL in share metadata.
func (s *ShareThumbnailService) Supports(name string) bool {
	return fileutil.RendersImageThumbnail(name) || (s.video.available() && videoDemuxer(name) != "")
}

func (s *ShareThumbnailService) renderFile(ctx context.Context, file File, info *model.FileInfo, width, height int) ([]byte, error) {
	return mediaThumbnails{video: s.video}.render(ctx, file, info, width, height)
}

// mediaThumbnails renders still images in Go, and hands video and the image
// formats Go cannot decode (HEIC, AVIF) to FFmpeg.
type mediaThumbnails struct{ video videoThumbnailer }

func newMediaThumbnails() mediaThumbnails { return mediaThumbnails{video: newVideoThumbnailer()} }

func (m mediaThumbnails) render(ctx context.Context, file File, info *model.FileInfo, width, height int) ([]byte, error) {
	if demuxer := videoDemuxer(info.Name); demuxer != "" {
		return m.video.render(ctx, file, demuxer, width, height)
	}
	return renderImageThumbnail(ctx, file, info, width, height)
}

func (s *thumbnailService) Render(
	ctx context.Context,
	path string,
	width int,
	height int,
	ifNoneMatch string,
) (*Thumbnail, error) {
	select {
	case s.slots <- struct{}{}:
		defer func() { <-s.slots }()
	case <-ctx.Done():
		return nil, ctx.Err()
	}

	file, info, err := s.open(ctx, path)
	if err != nil {
		return nil, err
	}
	defer file.Close()

	width = min(s.maxOutput, max(16, width))
	height = min(s.maxOutput, max(16, height))
	key := thumbnailCacheKey{
		path:    path,
		modTime: info.ModTime.UnixNano(),
		size:    info.Size,
		width:   width,
		height:  height,
	}
	etag := thumbnailETag(key)
	if cached, ok := s.cache.get(key); ok {
		if ifNoneMatch == etag {
			return nil, ErrThumbnailNotModified
		}
		return cached, nil
	}
	if s.trustUncachedETag && ifNoneMatch == etag {
		return nil, ErrThumbnailNotModified
	}
	// The file is open as the person asking, so a thumbnail on disk is theirs to see.
	diskName := ""
	if id, ok := openFileIdentity(file); ok && s.disk != nil {
		diskName = diskKey(id, info.Size, info.ModTime, width, height)
		if content, ok := s.disk.get(diskName); ok {
			thumbnail := &Thumbnail{Content: content, ETag: etag}
			s.cache.add(key, thumbnail)
			if ifNoneMatch == etag {
				return nil, ErrThumbnailNotModified
			}
			return thumbnail, nil
		}
	}
	content, err := s.render(ctx, file, info, width, height)
	if err != nil {
		return nil, err
	}
	if err := ctx.Err(); err != nil {
		return nil, err
	}
	thumbnail := &Thumbnail{Content: content, ETag: etag}
	s.cache.add(key, thumbnail)
	if diskName != "" {
		s.disk.put(diskName, content)
	}
	// Public previews can fall back to a different image when a decoder is unavailable.
	if ifNoneMatch == etag {
		return nil, ErrThumbnailNotModified
	}
	return thumbnail, nil
}

func thumbnailSourceWithinLimits(width, height int) bool {
	if width <= 0 || height <= 0 || width > maxThumbnailDimension || height > maxThumbnailDimension {
		return false
	}
	return int64(width)*int64(height) <= maxThumbnailSourcePixels
}

func fitDimensions(sourceWidth, sourceHeight, maxWidth, maxHeight int) (int, int) {
	if sourceWidth <= 0 || sourceHeight <= 0 {
		return 1, 1
	}
	if sourceWidth <= maxWidth && sourceHeight <= maxHeight {
		return sourceWidth, sourceHeight
	}

	if sourceWidth*maxHeight > sourceHeight*maxWidth {
		return maxWidth, max(1, sourceHeight*maxWidth/sourceWidth)
	}
	return max(1, sourceWidth*maxHeight/sourceHeight), maxHeight
}

type thumbnailCacheKey struct {
	path    string
	modTime int64
	size    int64
	width   int
	height  int
}

type thumbnailCacheEntry struct {
	key       thumbnailCacheKey
	thumbnail Thumbnail
}

type thumbnailCache struct {
	mu      sync.Mutex
	entries map[thumbnailCacheKey]*list.Element
	lru     *list.List
	bytes   int64
}

func newThumbnailCache() *thumbnailCache {
	return &thumbnailCache{
		entries: make(map[thumbnailCacheKey]*list.Element),
		lru:     list.New(),
	}
}

func thumbnailETag(key thumbnailCacheKey) string {
	identity := fmt.Sprintf("%s\x00%d\x00%d\x00%d\x00%d", key.path, key.modTime, key.size, key.width, key.height)
	sum := sha256.Sum256([]byte(identity))
	return fmt.Sprintf(`W/"%x"`, sum[:16])
}

func (c *thumbnailCache) get(key thumbnailCacheKey) (*Thumbnail, bool) {
	c.mu.Lock()
	defer c.mu.Unlock()
	c.removeStalePathEntries(key)

	element, ok := c.entries[key]
	if !ok {
		return nil, false
	}
	c.lru.MoveToFront(element)
	entry := element.Value.(thumbnailCacheEntry)
	thumbnail := entry.thumbnail
	thumbnail.Content = bytes.Clone(thumbnail.Content)
	return &thumbnail, true
}

func (c *thumbnailCache) add(key thumbnailCacheKey, thumbnail *Thumbnail) {
	size := int64(len(thumbnail.Content))
	if size == 0 || size > maxThumbnailCacheBytes {
		return
	}

	c.mu.Lock()
	defer c.mu.Unlock()
	c.removeStalePathEntries(key)
	if existing, ok := c.entries[key]; ok {
		c.remove(existing)
	}

	entry := thumbnailCacheEntry{key: key, thumbnail: Thumbnail{
		Content: bytes.Clone(thumbnail.Content),
		ETag:    thumbnail.ETag,
	}}
	c.entries[key] = c.lru.PushFront(entry)
	c.bytes += size
	for len(c.entries) > maxThumbnailCacheEntries || c.bytes > maxThumbnailCacheBytes {
		c.remove(c.lru.Back())
	}
}

func (c *thumbnailCache) removeStalePathEntries(key thumbnailCacheKey) {
	for element := c.lru.Back(); element != nil; {
		previous := element.Prev()
		entry := element.Value.(thumbnailCacheEntry)
		if entry.key.path == key.path && (entry.key.modTime != key.modTime || entry.key.size != key.size) {
			c.remove(element)
		}
		element = previous
	}
}

func (c *thumbnailCache) remove(element *list.Element) {
	if element == nil {
		return
	}
	entry := element.Value.(thumbnailCacheEntry)
	delete(c.entries, entry.key)
	c.bytes -= int64(len(entry.thumbnail.Content))
	c.lru.Remove(element)
}

func (c *thumbnailCache) stats() (int, int64) {
	c.mu.Lock()
	defer c.mu.Unlock()
	return len(c.entries), c.bytes
}
