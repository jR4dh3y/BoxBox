package extract

import (
	"bytes"
	"encoding/binary"
	"io"
	"math"
	"strings"
	"time"
)

// box is one ISO base media box: MP4, MOV, M4A, HEIC and AVIF are built of them.
type box struct {
	kind  string
	start int64 // first byte after the header
	end   int64
}

// boxes lists the boxes between start and end.
func boxes(r io.ReaderAt, start, end int64) []box {
	var list []box
	var head [16]byte
	for offset := start; offset+8 <= end && len(list) < 4096; {
		if _, err := r.ReadAt(head[:8], offset); err != nil {
			break
		}
		size := int64(binary.BigEndian.Uint32(head[:]))
		kind := string(head[4:8])
		headerLen := int64(8)
		switch size {
		case 1:
			if _, err := r.ReadAt(head[8:16], offset+8); err != nil {
				return list
			}
			size = int64(binary.BigEndian.Uint64(head[8:]))
			headerLen = 16
		case 0:
			size = end - offset
		}
		if size < headerLen || offset+size > end {
			break
		}
		list = append(list, box{kind: kind, start: offset + headerLen, end: offset + size})
		offset += size
	}
	return list
}

func child(r io.ReaderAt, parent box, kind string, skip int64) (box, bool) {
	for _, b := range boxes(r, parent.start+skip, parent.end) {
		if b.kind == kind {
			return b, true
		}
	}
	return box{}, false
}

func readBytes(r io.ReaderAt, b box, limit int64) []byte {
	n := min(b.end-b.start, limit)
	if n <= 0 {
		return nil
	}
	buf := make([]byte, n)
	read, _ := r.ReadAt(buf, b.start)
	return buf[:read]
}

// Media is what an audio or video file's header says about it.
type Media struct {
	Taken    *time.Time
	Duration time.Duration
	Width    int
	Height   int
	// Tags are a recording's title, artist and album.
	Tags string
}

// macEpoch is where QuickTime counts seconds from.
var macEpoch = time.Date(1904, 1, 1, 0, 0, 0, 0, time.UTC)

func readISOMedia(r io.ReaderAt, size int64) Media {
	var m Media
	file := box{start: 0, end: size}
	moov, ok := child(r, file, "moov", 0)
	if !ok {
		return m
	}
	if mvhd, ok := child(r, moov, "mvhd", 0); ok {
		data := readBytes(r, mvhd, 40)
		var created uint64
		var scale, duration uint64
		if len(data) >= 32 && data[0] == 1 {
			created, scale, duration = binary.BigEndian.Uint64(data[4:]), uint64(binary.BigEndian.Uint32(data[20:])), binary.BigEndian.Uint64(data[24:])
		} else if len(data) >= 20 {
			created, scale, duration = uint64(binary.BigEndian.Uint32(data[4:])), uint64(binary.BigEndian.Uint32(data[12:])), uint64(binary.BigEndian.Uint32(data[16:]))
		}
		if scale > 0 && duration < math.MaxInt64/uint64(time.Second) {
			m.Duration = time.Duration(duration) * time.Second / time.Duration(scale)
		}
		// Cameras without a clock write zero, and some write the year 1970.
		if created > 2082844800+86400*365 && created < 1<<40 {
			t := macEpoch.Add(time.Duration(created) * time.Second)
			floating := floatingInstant(t)
			m.Taken = &floating
		}
	}
	for _, trak := range boxes(r, moov.start, moov.end) {
		if trak.kind != "trak" {
			continue
		}
		mdia, ok := child(r, trak, "mdia", 0)
		if !ok {
			continue
		}
		hdlr, ok := child(r, mdia, "hdlr", 0)
		if !ok {
			continue
		}
		if handler := readBytes(r, hdlr, 12); len(handler) < 12 || string(handler[8:]) != "vide" {
			continue
		}
		if tkhd, ok := child(r, trak, "tkhd", 0); ok {
			data := readBytes(r, tkhd, 92)
			matrixAt, sizeAt := 40, 76
			if len(data) > 0 && data[0] == 1 {
				matrixAt, sizeAt = 52, 88
			}
			if len(data) >= sizeAt+8 {
				m.Width = int(binary.BigEndian.Uint32(data[sizeAt:]) >> 16)
				m.Height = int(binary.BigEndian.Uint32(data[sizeAt+4:]) >> 16)
				// A matrix with a zero first cell turns the picture a quarter.
				if binary.BigEndian.Uint32(data[matrixAt:]) == 0 {
					m.Width, m.Height = m.Height, m.Width
				}
			}
		}
		break
	}
	if meta, ok := child(r, moov, "meta", 0); ok {
		if taken, ok := appleCreationDate(r, meta); ok {
			m.Taken = &taken
		}
	}
	if udta, ok := child(r, moov, "udta", 0); ok {
		if meta, ok := child(r, udta, "meta", 0); ok {
			m.Tags = itunesTags(r, meta)
		}
	}
	return m
}

// appleCreationDate reads com.apple.quicktime.creationdate, which iPhones
// write with the zone the video was taken in.
func appleCreationDate(r io.ReaderAt, meta box) (time.Time, bool) {
	skip := int64(0)
	if _, ok := child(r, meta, "hdlr", 0); !ok {
		skip = 4
	}
	keys, ok := child(r, meta, "keys", skip)
	if !ok {
		return time.Time{}, false
	}
	data := readBytes(r, keys, 1<<16)
	if len(data) < 8 {
		return time.Time{}, false
	}
	index := 0
	for offset, n := 8, 0; offset+8 <= len(data); n++ {
		size := int(binary.BigEndian.Uint32(data[offset:]))
		if size < 8 || offset+size > len(data) {
			break
		}
		if string(data[offset+8:offset+size]) == "com.apple.quicktime.creationdate" {
			index = n + 1
			break
		}
		offset += size
	}
	if index == 0 {
		return time.Time{}, false
	}
	ilst, ok := child(r, meta, "ilst", skip)
	if !ok {
		return time.Time{}, false
	}
	for _, item := range boxes(r, ilst.start, ilst.end) {
		// Items keyed by keys are named by their one-based index.
		if int(binary.BigEndian.Uint32([]byte(item.kind))) != index {
			continue
		}
		if value, ok := child(r, item, "data", 0); ok {
			data := readBytes(r, value, 64)
			if len(data) <= 8 {
				continue
			}
			text := strings.TrimSpace(string(data[8:]))
			for _, layout := range []string{"2006-01-02T15:04:05-0700", "2006-01-02T15:04:05Z07:00"} {
				if t, err := time.Parse(layout, text); err == nil {
					floating := time.Date(t.Year(), t.Month(), t.Day(), t.Hour(), t.Minute(), t.Second(), 0, time.UTC)
					return floating, true
				}
			}
		}
	}
	return time.Time{}, false
}

func itunesTags(r io.ReaderAt, meta box) string {
	ilst, ok := child(r, meta, "ilst", 4)
	if !ok {
		return ""
	}
	var parts []string
	for _, item := range boxes(r, ilst.start, ilst.end) {
		switch item.kind {
		case "\xa9nam", "\xa9ART", "\xa9alb", "aART", "\xa9wrt":
			if value, ok := child(r, item, "data", 0); ok {
				if data := readBytes(r, value, 1024); len(data) > 8 {
					parts = append(parts, strings.TrimSpace(string(data[8:])))
				}
			}
		}
	}
	return strings.Join(parts, " ")
}

// floatingInstant shows an instant as this server's wall clock.
func floatingInstant(t time.Time) time.Time {
	local := t.In(time.Local)
	return time.Date(local.Year(), local.Month(), local.Day(), local.Hour(), local.Minute(), local.Second(), 0, time.UTC)
}

// readHEIF reads a HEIC or AVIF image's size and EXIF.
func readHEIF(r io.ReaderAt, size int64) Photo {
	var p Photo
	meta, ok := child(r, box{start: 0, end: size}, "meta", 0)
	if !ok {
		return p
	}
	// meta is a full box: four bytes of version and flags first.
	inner := box{start: meta.start + 4, end: meta.end}
	if iprp, ok := child(r, inner, "iprp", 0); ok {
		if ipco, ok := child(r, iprp, "ipco", 0); ok {
			for _, b := range boxes(r, ipco.start, ipco.end) {
				if b.kind != "ispe" {
					continue
				}
				data := readBytes(r, b, 12)
				if len(data) == 12 {
					w, h := int(binary.BigEndian.Uint32(data[4:])), int(binary.BigEndian.Uint32(data[8:]))
					// The largest is the full picture; others are thumbnails or tiles.
					if w*h > p.Width*p.Height {
						p.Width, p.Height = w, h
					}
				}
			}
		}
	}
	exifID, ok := heifExifItem(r, inner)
	if !ok {
		return p
	}
	offset, length, ok := heifItemLocation(r, inner, exifID)
	if !ok || length < 8 || length > 1<<20 {
		return p
	}
	data := make([]byte, length)
	if _, err := r.ReadAt(data, offset); err != nil {
		return p
	}
	skip := int(binary.BigEndian.Uint32(data))
	if 4+skip >= len(data) {
		return p
	}
	exif := readTIFF(bytes.TrimPrefix(data[4+skip:], []byte("Exif\x00\x00")))
	p.Taken, p.Camera = exif.Taken, exif.Camera
	return p
}

func heifExifItem(r io.ReaderAt, meta box) (uint32, bool) {
	iinf, ok := child(r, meta, "iinf", 0)
	if !ok {
		return 0, false
	}
	data := readBytes(r, iinf, 6)
	skip := int64(6)
	if len(data) > 0 && data[0] == 0 {
		skip = 4 + 2
	} else {
		skip = 4 + 4
	}
	for _, infe := range boxes(r, iinf.start+skip, iinf.end) {
		if infe.kind != "infe" {
			continue
		}
		d := readBytes(r, infe, 16)
		if len(d) < 4 || d[0] < 2 {
			continue
		}
		var id uint32
		var itemType string
		if d[0] == 2 && len(d) >= 12 {
			id, itemType = uint32(binary.BigEndian.Uint16(d[4:])), string(d[8:12])
		} else if len(d) >= 14 {
			id, itemType = binary.BigEndian.Uint32(d[4:]), string(d[10:14])
		}
		if itemType == "Exif" {
			return id, true
		}
	}
	return 0, false
}

func heifItemLocation(r io.ReaderAt, meta box, item uint32) (int64, int64, bool) {
	iloc, ok := child(r, meta, "iloc", 0)
	if !ok {
		return 0, 0, false
	}
	d := readBytes(r, iloc, 1<<16)
	if len(d) < 8 {
		return 0, 0, false
	}
	version := d[0]
	offsetSize, lengthSize, baseSize := int(d[4]>>4), int(d[4]&15), int(d[5]>>4)
	indexSize := 0
	if version == 1 || version == 2 {
		indexSize = int(d[5] & 15)
	}
	pos := 6
	read := func(n int) (uint64, bool) {
		if pos+n > len(d) {
			return 0, false
		}
		var v uint64
		for i := 0; i < n; i++ {
			v = v<<8 | uint64(d[pos+i])
		}
		pos += n
		return v, true
	}
	countSize := 2
	if version == 2 {
		countSize = 4
	}
	count, ok := read(countSize)
	if !ok {
		return 0, 0, false
	}
	for i := uint64(0); i < count && i < 4096; i++ {
		idSize := 2
		if version == 2 {
			idSize = 4
		}
		id, ok1 := read(idSize)
		if version == 1 || version == 2 {
			if _, ok := read(2); !ok {
				return 0, 0, false
			}
		}
		if _, ok := read(2); !ok { // data reference index
			return 0, 0, false
		}
		base, ok2 := read(baseSize)
		extents, ok3 := read(2)
		if !ok1 || !ok2 || !ok3 {
			return 0, 0, false
		}
		var offset, length uint64
		for e := uint64(0); e < extents; e++ {
			if _, ok := read(indexSize); !ok {
				return 0, 0, false
			}
			o, okO := read(offsetSize)
			l, okL := read(lengthSize)
			if !okO || !okL {
				return 0, 0, false
			}
			if e == 0 {
				offset, length = o, l
			}
		}
		if uint32(id) == item {
			return int64(base + offset), int64(length), true
		}
	}
	return 0, 0, false
}

// readMatroska reads an MKV or WebM file's date, length and picture size.
func readMatroska(r io.ReaderAt, size int64) Media {
	var m Media
	ebml := ebmlReader{r: r, end: size}
	segment, ok := ebml.find(0, size, 0x18538067)
	if !ok {
		return m
	}
	scale := uint64(1_000_000)
	if info, ok := ebml.find(segment.start, segment.end, 0x1549a966); ok {
		if s, ok := ebml.find(info.start, info.end, 0x2ad7b1); ok {
			scale = ebml.uint(s)
		}
		if d, ok := ebml.find(info.start, info.end, 0x4489); ok {
			if ticks := ebml.float(d); ticks > 0 {
				m.Duration = time.Duration(ticks * float64(scale))
			}
		}
		if d, ok := ebml.find(info.start, info.end, 0x4461); ok {
			ns := int64(ebml.uint(d))
			t := floatingInstant(time.Date(2001, 1, 1, 0, 0, 0, 0, time.UTC).Add(time.Duration(ns)))
			m.Taken = &t
		}
	}
	if tracks, ok := ebml.find(segment.start, segment.end, 0x1654ae6b); ok {
		for _, entry := range ebml.children(tracks.start, tracks.end) {
			if entry.id != 0xae {
				continue
			}
			if video, ok := ebml.find(entry.start, entry.end, 0xe0); ok {
				if w, ok := ebml.find(video.start, video.end, 0xb0); ok {
					m.Width = int(ebml.uint(w))
				}
				if h, ok := ebml.find(video.start, video.end, 0xba); ok {
					m.Height = int(ebml.uint(h))
				}
				break
			}
		}
	}
	return m
}

type element struct {
	id         uint64
	start, end int64
}

type ebmlReader struct {
	r   io.ReaderAt
	end int64
}

// vint reads an EBML variable-length number at offset.
func (e ebmlReader) vint(offset int64, keepMarker bool) (uint64, int, bool) {
	var first [1]byte
	if _, err := e.r.ReadAt(first[:], offset); err != nil || first[0] == 0 {
		return 0, 0, false
	}
	length := 1
	for mask := byte(0x80); first[0]&mask == 0; mask >>= 1 {
		length++
	}
	buf := make([]byte, length)
	if _, err := e.r.ReadAt(buf, offset); err != nil {
		return 0, 0, false
	}
	value := uint64(buf[0])
	if !keepMarker {
		value &= uint64(0xff >> length)
	}
	for _, b := range buf[1:] {
		value = value<<8 | uint64(b)
	}
	return value, length, true
}

func (e ebmlReader) children(start, end int64) []element {
	var list []element
	for offset := start; offset < end && len(list) < 4096; {
		id, idLen, ok := e.vint(offset, true)
		if !ok {
			break
		}
		size, sizeLen, ok := e.vint(offset+int64(idLen), false)
		if !ok {
			break
		}
		body := offset + int64(idLen+sizeLen)
		// An unknown size runs to the end of the parent.
		elemEnd := body + int64(size)
		if size == (1<<(7*sizeLen))-1 || elemEnd > end || elemEnd < body {
			elemEnd = end
		}
		list = append(list, element{id: id, start: body, end: elemEnd})
		offset = elemEnd
	}
	return list
}

func (e ebmlReader) find(start, end int64, id uint64) (element, bool) {
	for _, el := range e.children(start, end) {
		if el.id == id {
			return el, true
		}
		// Clusters hold the frames; nothing this reader wants comes after them.
		if el.id == 0x1f43b675 {
			break
		}
	}
	return element{}, false
}

func (e ebmlReader) bytes(el element) []byte {
	n := el.end - el.start
	if n <= 0 || n > 8 {
		return nil
	}
	buf := make([]byte, n)
	if _, err := e.r.ReadAt(buf, el.start); err != nil {
		return nil
	}
	return buf
}

func (e ebmlReader) uint(el element) uint64 {
	var v uint64
	for _, b := range e.bytes(el) {
		v = v<<8 | uint64(b)
	}
	return v
}

func (e ebmlReader) float(el element) float64 {
	b := e.bytes(el)
	switch len(b) {
	case 4:
		return float64(math.Float32frombits(binary.BigEndian.Uint32(b)))
	case 8:
		return math.Float64frombits(binary.BigEndian.Uint64(b))
	}
	return 0
}
