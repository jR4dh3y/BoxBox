package extract

import (
	"bytes"
	"encoding/binary"
	"io"
	"strings"
	"time"
)

// Photo is what an image's header says about it.
type Photo struct {
	Taken  *time.Time
	Width  int
	Height int
	Camera string
}

const maxHeaderScan = 4 << 20

// readPhoto reads the capture time, size and camera of an image without
// decoding its pixels.
func readPhoto(r io.ReaderAt, size int64, header []byte) Photo {
	t, ok := Sniff(header)
	if !ok {
		return Photo{}
	}
	switch t.Mime {
	case typeJPEG.Mime:
		return readJPEG(r, size)
	case typePNG.Mime:
		return readPNG(r, size)
	case typeWebP.Mime:
		return readWebP(r, size)
	case typeGIF.Mime:
		if len(header) >= 10 {
			return Photo{Width: int(binary.LittleEndian.Uint16(header[6:])), Height: int(binary.LittleEndian.Uint16(header[8:]))}
		}
	case typeBMP.Mime:
		if len(header) >= 26 {
			h := int(int32(binary.LittleEndian.Uint32(header[22:])))
			return Photo{Width: int(int32(binary.LittleEndian.Uint32(header[18:]))), Height: max(h, -h)}
		}
	case typeTIFF.Mime:
		buf := make([]byte, min(size, maxHeaderScan))
		n, _ := r.ReadAt(buf, 0)
		return readTIFF(buf[:n])
	case typeHEIC.Mime, typeAVIF.Mime:
		return readHEIF(r, size)
	}
	return Photo{}
}

func readJPEG(r io.ReaderAt, size int64) Photo {
	var p Photo
	offset := int64(2)
	var segment [4]byte
	for offset+4 <= size && offset < maxHeaderScan {
		if _, err := r.ReadAt(segment[:], offset); err != nil {
			break
		}
		if segment[0] != 0xff {
			break
		}
		marker := segment[1]
		if marker == 0xff {
			offset++
			continue
		}
		length := int64(binary.BigEndian.Uint16(segment[2:]))
		if length < 2 {
			break
		}
		body := offset + 4
		switch {
		case marker == 0xe1 && p.Camera == "" && p.Taken == nil:
			data := make([]byte, length-2)
			if _, err := r.ReadAt(data, body); err == nil && bytes.HasPrefix(data, []byte("Exif\x00\x00")) {
				exif := readTIFF(data[6:])
				p.Taken, p.Camera = exif.Taken, exif.Camera
				if exif.Width > 0 {
					p.Width, p.Height = exif.Width, exif.Height
				}
			}
		case marker >= 0xc0 && marker <= 0xcf && marker != 0xc4 && marker != 0xc8 && marker != 0xcc:
			var frame [5]byte
			if _, err := r.ReadAt(frame[:], body); err == nil && p.Width == 0 {
				p.Height, p.Width = int(binary.BigEndian.Uint16(frame[1:])), int(binary.BigEndian.Uint16(frame[3:]))
			}
			return p
		case marker == 0xda:
			return p
		}
		offset = body + length - 2
	}
	return p
}

func readPNG(r io.ReaderAt, size int64) Photo {
	var p Photo
	offset := int64(8)
	var head [8]byte
	for offset+8 <= size && offset < maxHeaderScan {
		if _, err := r.ReadAt(head[:], offset); err != nil {
			break
		}
		length := int64(binary.BigEndian.Uint32(head[:]))
		kind := string(head[4:])
		switch kind {
		case "IHDR":
			var dims [8]byte
			if _, err := r.ReadAt(dims[:], offset+8); err == nil {
				p.Width, p.Height = int(binary.BigEndian.Uint32(dims[:])), int(binary.BigEndian.Uint32(dims[4:]))
			}
		case "eXIf":
			if length < 1<<20 {
				data := make([]byte, length)
				if _, err := r.ReadAt(data, offset+8); err == nil {
					exif := readTIFF(data)
					p.Taken, p.Camera = exif.Taken, exif.Camera
				}
			}
		case "IDAT", "IEND":
			return p
		}
		offset += 12 + length
	}
	return p
}

func readWebP(r io.ReaderAt, size int64) Photo {
	var p Photo
	offset := int64(12)
	var head [8]byte
	for offset+8 <= size && offset < maxHeaderScan {
		if _, err := r.ReadAt(head[:], offset); err != nil {
			break
		}
		length := int64(binary.LittleEndian.Uint32(head[4:]))
		body := offset + 8
		switch string(head[:4]) {
		case "VP8X":
			var c [10]byte
			if _, err := r.ReadAt(c[:], body); err == nil {
				p.Width = 1 + int(uint32(c[4])|uint32(c[5])<<8|uint32(c[6])<<16)
				p.Height = 1 + int(uint32(c[7])|uint32(c[8])<<8|uint32(c[9])<<16)
			}
		case "VP8 ":
			var c [10]byte
			if _, err := r.ReadAt(c[:], body); err == nil && p.Width == 0 {
				p.Width, p.Height = int(binary.LittleEndian.Uint16(c[6:])&0x3fff), int(binary.LittleEndian.Uint16(c[8:])&0x3fff)
			}
		case "VP8L":
			var c [5]byte
			if _, err := r.ReadAt(c[:], body); err == nil && p.Width == 0 {
				bits := binary.LittleEndian.Uint32(c[1:])
				p.Width, p.Height = int(bits&0x3fff)+1, int(bits>>14&0x3fff)+1
			}
		case "EXIF":
			if length < 1<<20 {
				data := make([]byte, length)
				if _, err := r.ReadAt(data, body); err == nil {
					data = bytes.TrimPrefix(data, []byte("Exif\x00\x00"))
					exif := readTIFF(data)
					p.Taken, p.Camera = exif.Taken, exif.Camera
				}
			}
		}
		offset = body + length + length%2
	}
	return p
}

// readTIFF reads EXIF from a TIFF structure: an EXIF block, a TIFF image or a
// camera raw file built on TIFF.
func readTIFF(data []byte) Photo {
	var p Photo
	if len(data) < 8 {
		return p
	}
	var order binary.ByteOrder
	switch string(data[:2]) {
	case "II":
		order = binary.LittleEndian
	case "MM":
		order = binary.BigEndian
	default:
		return p
	}
	t := tiff{data: data, order: order}
	ifd0 := t.dir(int(order.Uint32(data[4:])))
	make_, model := strings.TrimSpace(t.text(ifd0[0x010f])), strings.TrimSpace(t.text(ifd0[0x0110]))
	switch {
	case model == "":
		p.Camera = make_
	case make_ == "" || strings.HasPrefix(strings.ToLower(model), strings.ToLower(strings.Fields(make_)[0])):
		p.Camera = model
	default:
		p.Camera = make_ + " " + model
	}
	orientation := t.number(ifd0[0x0112])
	width, height := t.number(ifd0[0x0100]), t.number(ifd0[0x0101])
	// The wall clock without its zone is what the gallery groups by.
	taken := t.text(ifd0[0x0132])
	if exifAt, ok := ifd0[0x8769]; ok {
		exif := t.dir(t.number(exifAt))
		if original := t.text(exif[0x9003]); original != "" {
			taken = original
		} else if digitized := t.text(exif[0x9004]); digitized != "" {
			taken = digitized
		}
		if w, h := t.number(exif[0xa002]), t.number(exif[0xa003]); w > 0 && h > 0 {
			width, height = w, h
		}
	}
	if orientation >= 5 && orientation <= 8 {
		width, height = height, width
	}
	p.Width, p.Height = width, height
	if when, ok := parseEXIFTime(taken); ok {
		p.Taken = &when
	}
	return p
}

// parseEXIFTime reads "2006:01:02 15:04:05" as a floating wall clock.
func parseEXIFTime(s string) (time.Time, bool) {
	s = strings.TrimSpace(strings.TrimRight(s, "\x00"))
	if len(s) < 19 {
		return time.Time{}, false
	}
	t, err := time.Parse("2006:01:02 15:04:05", s[:19])
	if err != nil || t.Year() < 1900 {
		return time.Time{}, false
	}
	return t, true
}

type tiffEntry struct {
	kind, count uint32
	value       []byte
}

type tiff struct {
	data  []byte
	order binary.ByteOrder
}

var tiffTypeSize = map[uint16]uint32{1: 1, 2: 1, 3: 2, 4: 4, 5: 8, 7: 1, 9: 4, 10: 8}

func (t tiff) dir(offset int) map[uint16]tiffEntry {
	entries := map[uint16]tiffEntry{}
	if offset <= 0 || offset+2 > len(t.data) {
		return entries
	}
	count := int(t.order.Uint16(t.data[offset:]))
	for i := 0; i < count && i < 512; i++ {
		at := offset + 2 + i*12
		if at+12 > len(t.data) {
			break
		}
		tag, kind, n := t.order.Uint16(t.data[at:]), t.order.Uint16(t.data[at+2:]), t.order.Uint32(t.data[at+4:])
		unit, known := tiffTypeSize[kind]
		if !known || n > 1<<16 {
			continue
		}
		size := unit * n
		value := t.data[at+8 : at+12]
		if size > 4 {
			start := int(t.order.Uint32(t.data[at+8:]))
			if start < 0 || start+int(size) > len(t.data) {
				continue
			}
			value = t.data[start : start+int(size)]
		}
		entries[tag] = tiffEntry{kind: uint32(kind), count: n, value: value}
	}
	return entries
}

func (t tiff) text(e tiffEntry) string {
	if e.kind != 2 {
		return ""
	}
	return strings.TrimRight(string(e.value[:min(int(e.count), len(e.value))]), "\x00 ")
}

func (t tiff) number(e tiffEntry) int {
	switch e.kind {
	case 3:
		if len(e.value) >= 2 {
			return int(t.order.Uint16(e.value))
		}
	case 4, 9:
		if len(e.value) >= 4 {
			return int(t.order.Uint32(e.value))
		}
	}
	return 0
}
