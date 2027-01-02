// Package extract reads what the catalog stores about a file: its kind, its
// capture date and size in pixels or time, and the words inside it. Every
// reader takes an untrusted file, reads within fixed limits and never panics.
package extract

import (
	"path"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
)

var kindsByExtension = map[string]catalog.Kind{}

func init() {
	groups := map[catalog.Kind]string{
		catalog.KindImage:    "jpg jpeg jpe jfif png gif webp bmp tif tiff heic heif avif svg ico dng cr2 cr3 nef arw orf rw2 pef raf srw",
		catalog.KindVideo:    "mp4 m4v mov mkv webm avi wmv mpg mpeg m2ts mts 3gp ogv flv",
		catalog.KindAudio:    "mp3 m4a aac flac wav ogg oga opus wma aiff aif alac",
		catalog.KindPDF:      "pdf",
		catalog.KindDocument: "doc docx odt rtf xls xlsx ods csv tsv ppt pptx odp epub pages numbers key",
		catalog.KindText:     "txt md markdown rst org log json yaml yml toml ini conf cfg xml html htm css js mjs ts tsx jsx go rs py rb java kt c h cpp hpp cs swift php sh bash zsh fish sql srt vtt tex",
		catalog.KindArchive:  "zip tar gz tgz bz2 xz zst 7z rar iso",
	}
	for kind, list := range groups {
		for _, ext := range strings.Fields(list) {
			kindsByExtension[ext] = kind
		}
	}
}

// Extension returns the lowercase extension without its dot.
func Extension(name string) string {
	return strings.ToLower(strings.TrimPrefix(path.Ext(name), "."))
}

// KindOf guesses a file's kind from its name. Reading the contents can refine
// it later, but listings must be fast.
func KindOf(name string, isDir bool) catalog.Kind {
	if isDir {
		return catalog.KindFolder
	}
	if kind, ok := kindsByExtension[Extension(name)]; ok {
		return kind
	}
	return catalog.KindOther
}
