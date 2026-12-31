package extract

import (
	"bytes"
	"encoding/binary"
	"io"
	"regexp"
	"strings"
	"unicode"
	"unicode/utf16"
	"unicode/utf8"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
)

const (
	// maxTextRead bounds how much of a text file is read.
	maxTextRead = 1 << 20
	// maxFileText bounds the text kept from one file of any kind.
	maxFileText = 2 << 20
	// chunkSize is roughly how many characters one part holds, so a match
	// points near its place and an embedding covers one passage.
	chunkSize = 2000
)

// decodeText turns raw bytes into UTF-8, following a UTF-16 byte order mark.
func decodeText(b []byte) string {
	switch {
	case bytes.HasPrefix(b, []byte{0xef, 0xbb, 0xbf}):
		b = b[3:]
	case bytes.HasPrefix(b, []byte{0xff, 0xfe}), bytes.HasPrefix(b, []byte{0xfe, 0xff}):
		order := binary.ByteOrder(binary.LittleEndian)
		if b[0] == 0xfe {
			order = binary.BigEndian
		}
		b = b[2:]
		units := make([]uint16, len(b)/2)
		for i := range units {
			units[i] = order.Uint16(b[2*i:])
		}
		return string(utf16.Decode(units))
	}
	if utf8.Valid(b) {
		return string(b)
	}
	return strings.ToValidUTF8(string(b), "")
}

var (
	htmlDrop  = regexp.MustCompile(`(?is)<(script|style|head)\b.*?</(script|style|head)>`)
	htmlBreak = regexp.MustCompile(`(?i)<(br|/p|/div|/li|/tr|/h[1-6])\b[^>]*>`)
	htmlTag   = regexp.MustCompile(`(?s)<[^>]*>`)
	cueTime   = regexp.MustCompile(`^\s*(\d+\s*$|\d{1,2}:\d{2}(:\d{2})?[.,]\d{3}\s*-->.*$|WEBVTT.*$)`)
	entities  = strings.NewReplacer("&nbsp;", " ", "&amp;", "&", "&lt;", "<", "&gt;", ">", "&quot;", `"`, "&#39;", "'", "&apos;", "'")
)

func stripHTML(s string) string {
	s = htmlDrop.ReplaceAllString(s, " ")
	s = htmlBreak.ReplaceAllString(s, "\n")
	return entities.Replace(htmlTag.ReplaceAllString(s, " "))
}

func stripCues(s string) string {
	var b strings.Builder
	for line := range strings.SplitSeq(s, "\n") {
		if cueTime.MatchString(line) {
			continue
		}
		b.WriteString(htmlTag.ReplaceAllString(line, ""))
		b.WriteByte('\n')
	}
	return b.String()
}

func readText(r io.ReaderAt, size int64, ext string) []catalog.Part {
	buf := make([]byte, min(size, maxTextRead))
	n, _ := r.ReadAt(buf, 0)
	buf = buf[:n]
	if !LooksLikeText(buf[:min(len(buf), 8192)]) {
		return nil
	}
	text := decodeText(buf)
	switch ext {
	case "html", "htm", "xhtml":
		text = stripHTML(text)
	case "srt", "vtt":
		text = stripCues(text)
	}
	return chunks(text, catalog.SourceText, 0)
}

// clean collapses runs of space, keeping one line break between paragraphs.
func clean(s string) string {
	var b strings.Builder
	space, newline := false, false
	for _, r := range s {
		switch {
		case r == '\n' || r == '\r':
			newline = true
		case unicode.IsSpace(r) || unicode.IsControl(r):
			space = true
		default:
			if b.Len() > 0 {
				if newline {
					b.WriteByte('\n')
				} else if space {
					b.WriteByte(' ')
				}
			}
			space, newline = false, false
			b.WriteRune(r)
		}
	}
	return b.String()
}

// chunks splits text into parts near chunkSize, at line or word breaks.
func chunks(text string, source catalog.Source, page int) []catalog.Part {
	text = clean(text)
	if len(text) > maxFileText {
		text = strings.ToValidUTF8(text[:maxFileText], "")
	}
	var parts []catalog.Part
	for text != "" {
		cut := len(text)
		if cut > chunkSize {
			cut = chunkSize
			if i := strings.LastIndexByte(text[:cut], '\n'); i > chunkSize/2 {
				cut = i
			} else if i := strings.LastIndexByte(text[:cut], ' '); i > chunkSize/2 {
				cut = i
			}
			for cut > 0 && !utf8.RuneStart(text[cut]) {
				cut--
			}
		}
		if body := strings.TrimSpace(text[:cut]); body != "" {
			parts = append(parts, catalog.Part{Source: source, Page: page, At: -1, Body: body})
		}
		text = text[cut:]
	}
	return parts
}

// usable reports whether extracted text is words rather than the noise a
// font without a character map produces.
func usable(text string) bool {
	letters, total := 0, 0
	for _, r := range text {
		if unicode.IsSpace(r) {
			continue
		}
		total++
		if unicode.IsLetter(r) || unicode.IsDigit(r) || strings.ContainsRune(".,;:!?()-'\"/%€$£&@#+", r) {
			letters++
		}
	}
	return total >= 20 && letters*100 >= total*85
}
