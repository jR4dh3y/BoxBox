package extract

import (
	"bytes"
	"encoding/binary"
	"io"
	"strings"
	"time"
	"unicode/utf16"
)

// readID3 reads an MP3's ID3v2 title, artist and album.
func readID3(r io.ReaderAt, size int64) Media {
	var m Media
	head := make([]byte, 10)
	if _, err := r.ReadAt(head, 0); err != nil || string(head[:3]) != "ID3" {
		return m
	}
	version := head[3]
	tagSize := int64(synchsafe(head[6:10]))
	if tagSize <= 0 || tagSize > min(size, 4<<20) {
		return m
	}
	tag := make([]byte, tagSize)
	if _, err := r.ReadAt(tag, 10); err != nil {
		return m
	}
	var parts []string
	for offset := 0; offset+10 <= len(tag); {
		id := string(tag[offset : offset+4])
		if id[0] == 0 {
			break
		}
		var frameSize int
		if version >= 4 {
			frameSize = int(synchsafe(tag[offset+4 : offset+8]))
		} else {
			frameSize = int(binary.BigEndian.Uint32(tag[offset+4:]))
		}
		body := offset + 10
		if frameSize <= 0 || body+frameSize > len(tag) {
			break
		}
		switch id {
		case "TIT2", "TPE1", "TALB", "TPE2", "TCOM":
			if text := id3Text(tag[body : body+frameSize]); text != "" {
				parts = append(parts, text)
			}
		}
		offset = body + frameSize
	}
	m.Tags = strings.Join(parts, " ")
	return m
}

func synchsafe(b []byte) uint32 {
	return uint32(b[0]&0x7f)<<21 | uint32(b[1]&0x7f)<<14 | uint32(b[2]&0x7f)<<7 | uint32(b[3]&0x7f)
}

func id3Text(frame []byte) string {
	if len(frame) < 2 {
		return ""
	}
	encoding, data := frame[0], frame[1:]
	switch encoding {
	case 1, 2:
		order := binary.ByteOrder(binary.BigEndian)
		if encoding == 1 && len(data) >= 2 {
			if data[0] == 0xff && data[1] == 0xfe {
				order = binary.LittleEndian
			}
			data = data[2:]
		}
		units := make([]uint16, 0, len(data)/2)
		for i := 0; i+1 < len(data); i += 2 {
			units = append(units, order.Uint16(data[i:]))
		}
		return strings.TrimSpace(strings.TrimRight(string(utf16.Decode(units)), "\x00"))
	case 0:
		// Latin-1 maps one byte to one code point.
		runes := make([]rune, len(data))
		for i, b := range data {
			runes[i] = rune(b)
		}
		return strings.TrimSpace(strings.TrimRight(string(runes), "\x00"))
	default:
		return strings.TrimSpace(strings.TrimRight(string(data), "\x00"))
	}
}

// readFLAC reads a FLAC file's length and its Vorbis comments.
func readFLAC(r io.ReaderAt, size int64) Media {
	var m Media
	offset := int64(4)
	var head [4]byte
	for offset+4 <= size && offset < maxHeaderScan {
		if _, err := r.ReadAt(head[:], offset); err != nil {
			break
		}
		last, kind := head[0]&0x80 != 0, head[0]&0x7f
		length := int64(head[1])<<16 | int64(head[2])<<8 | int64(head[3])
		body := offset + 4
		switch kind {
		case 0:
			info := make([]byte, 18)
			if _, err := r.ReadAt(info, body); err == nil {
				rate := uint64(info[10])<<12 | uint64(info[11])<<4 | uint64(info[12])>>4
				samples := uint64(info[13]&0x0f)<<32 | uint64(binary.BigEndian.Uint32(info[14:]))
				if rate > 0 {
					m.Duration = time.Duration(samples * uint64(time.Second) / rate)
				}
			}
		case 4:
			if length < 1<<20 {
				data := make([]byte, length)
				if _, err := r.ReadAt(data, body); err == nil {
					m.Tags = vorbisTags(data)
				}
			}
		}
		if last {
			break
		}
		offset = body + length
	}
	return m
}

func vorbisTags(data []byte) string {
	if len(data) < 8 {
		return ""
	}
	vendor := int(binary.LittleEndian.Uint32(data))
	pos := 4 + vendor
	if pos+4 > len(data) {
		return ""
	}
	count := int(binary.LittleEndian.Uint32(data[pos:]))
	pos += 4
	var parts []string
	for i := 0; i < count && i < 256 && pos+4 <= len(data); i++ {
		n := int(binary.LittleEndian.Uint32(data[pos:]))
		pos += 4
		if n < 0 || pos+n > len(data) {
			break
		}
		key, value, found := bytes.Cut(data[pos:pos+n], []byte("="))
		pos += n
		if !found {
			continue
		}
		switch strings.ToUpper(string(key)) {
		case "TITLE", "ARTIST", "ALBUM", "ALBUMARTIST", "COMPOSER":
			parts = append(parts, strings.TrimSpace(string(value)))
		}
	}
	return strings.Join(parts, " ")
}
