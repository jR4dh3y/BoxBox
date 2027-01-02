package extract

import (
	"archive/zip"
	"encoding/xml"
	"io"
	"path"
	"regexp"
	"sort"
	"strconv"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
)

const (
	maxOfficeEntry   = 32 << 20
	maxOfficeEntries = 4096
)

var slideNumber = regexp.MustCompile(`(\d+)\.xml$`)

// readOffice reads the words of a Word, Excel, PowerPoint, OpenDocument or
// EPUB file. Slides keep their numbers as pages.
func readOffice(r io.ReaderAt, size int64, ext string) []catalog.Part {
	archive, err := zip.NewReader(r, size)
	if err != nil || len(archive.File) > maxOfficeEntries {
		return nil
	}
	entries := map[string]*zip.File{}
	for _, f := range archive.File {
		entries[f.Name] = f
	}
	words := func(name string, limit int, paragraphs ...string) string {
		if limit <= 0 {
			return ""
		}
		f, ok := entries[name]
		if !ok || f.UncompressedSize64 > maxOfficeEntry {
			return ""
		}
		return xmlText(f, limit, paragraphs)
	}
	var parts []catalog.Part
	switch ext {
	case "docx":
		parts = chunks(words("word/document.xml", maxFileText, "p", "br"), catalog.SourceText, 0)
	case "xlsx":
		// Typed cells live in the shared strings; the sheets hold mostly numbers.
		parts = chunks(words("xl/sharedStrings.xml", maxFileText, "si"), catalog.SourceText, 0)
	case "pptx":
		remaining := maxFileText
		for _, f := range sortedEntries(archive, "ppt/slides/slide") {
			if remaining <= 0 {
				break
			}
			page := 0
			if m := slideNumber.FindStringSubmatch(f.Name); m != nil {
				page, _ = strconv.Atoi(m[1])
			}
			text := words(f.Name, remaining, "p")
			remaining -= len(text)
			parts = append(parts, chunks(text, catalog.SourceText, page)...)
		}
	case "odt", "ods", "odp":
		parts = chunks(words("content.xml", maxFileText, "p", "h", "table-row", "page"), catalog.SourceText, 0)
	case "epub":
		var text strings.Builder
		for _, f := range archive.File {
			remaining := maxFileText - text.Len()
			if remaining <= 0 {
				break
			}
			switch strings.ToLower(path.Ext(f.Name)) {
			case ".xhtml", ".html", ".htm":
				text.WriteString(words(f.Name, remaining, "p", "div", "h1", "h2", "h3", "li", "br"))
				text.WriteByte('\n')
			}
		}
		parts = chunks(text.String(), catalog.SourceText, 0)
	}
	return parts
}

func sortedEntries(archive *zip.Reader, prefix string) []*zip.File {
	var list []*zip.File
	for _, f := range archive.File {
		if strings.HasPrefix(f.Name, prefix) && strings.HasSuffix(f.Name, ".xml") {
			list = append(list, f)
		}
	}
	number := func(name string) int {
		if m := slideNumber.FindStringSubmatch(name); m != nil {
			n, _ := strconv.Atoi(m[1])
			return n
		}
		return 0
	}
	sort.Slice(list, func(i, j int) bool { return number(list[i].Name) < number(list[j].Name) })
	return list
}

// xmlText collects character data up to limit bytes, starting a new line at
// the end of each element whose local name is in breaks.
func xmlText(f *zip.File, limit int, breaks []string) string {
	if limit <= 0 {
		return ""
	}
	rc, err := f.Open()
	if err != nil {
		return ""
	}
	defer rc.Close()
	decoder := xml.NewDecoder(io.LimitReader(rc, maxOfficeEntry))
	decoder.Strict = false
	var b strings.Builder
	for b.Len() < limit {
		token, err := decoder.Token()
		if err != nil {
			break
		}
		switch t := token.(type) {
		case xml.CharData:
			if rem := limit - b.Len(); len(t) > rem {
				b.WriteString(strings.ToValidUTF8(string(t[:rem]), ""))
				return b.String()
			}
			b.Write(t)
		case xml.EndElement:
			for _, name := range breaks {
				if t.Name.Local == name {
					b.WriteByte('\n')
					break
				}
			}
		case xml.StartElement:
			if t.Name.Local == "tab" || t.Name.Local == "s" {
				b.WriteByte(' ')
			}
		}
	}
	return b.String()
}
