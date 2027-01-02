package extract

import (
	"bytes"
	"encoding/binary"
	"unicode/utf8"
)

// Type is what a file's first bytes say it is.
type Type struct {
	Mime string
	// Name is how the type reads in a sentence, such as "a JPEG image".
	Name string
	// Extensions are the names this type normally ends in, preferred first.
	Extensions []string
}

var (
	typeJPEG = Type{"image/jpeg", "a JPEG image", []string{"jpg", "jpeg", "jpe", "jfif"}}
	typePNG  = Type{"image/png", "a PNG image", []string{"png"}}
	typeGIF  = Type{"image/gif", "a GIF image", []string{"gif"}}
	typeWebP = Type{"image/webp", "a WebP image", []string{"webp"}}
	typeBMP  = Type{"image/bmp", "a BMP image", []string{"bmp"}}
	typeTIFF = Type{"image/tiff", "a TIFF image", []string{"tif", "tiff", "dng", "nef", "cr2", "arw", "pef", "srw"}}
	typeHEIC = Type{"image/heic", "a HEIC image", []string{"heic", "heif"}}
	typeAVIF = Type{"image/avif", "an AVIF image", []string{"avif"}}
	typePDF  = Type{"application/pdf", "a PDF", []string{"pdf", "ai"}}
	typeZIP  = Type{"application/zip", "a ZIP archive", []string{"zip", "docx", "xlsx", "pptx", "odt", "ods", "odp", "epub", "jar", "apk", "cbz", "pages", "numbers", "key", "kmz", "xpi", "whl", "nupkg", "3mf", "vsix", "ipa"}}
	typeGzip = Type{"application/gzip", "a gzip file", []string{"gz", "tgz"}}
	type7z   = Type{"application/x-7z-compressed", "a 7z archive", []string{"7z"}}
	typeRAR  = Type{"application/vnd.rar", "a RAR archive", []string{"rar", "cbr"}}
	typeXZ   = Type{"application/x-xz", "an XZ file", []string{"xz", "txz"}}
	typeZstd = Type{"application/zstd", "a Zstandard file", []string{"zst", "tzst"}}
	typeMP3  = Type{"audio/mpeg", "an MP3", []string{"mp3"}}
	typeFLAC = Type{"audio/flac", "a FLAC file", []string{"flac"}}
	typeOgg  = Type{"audio/ogg", "an Ogg file", []string{"ogg", "oga", "opus", "ogv", "spx"}}
	typeWAV  = Type{"audio/wav", "a WAV file", []string{"wav", "wave"}}
	typeAVI  = Type{"video/x-msvideo", "an AVI video", []string{"avi"}}
	typeMP4  = Type{"video/mp4", "an MP4", []string{"mp4", "m4v", "m4a", "m4b", "mov", "3gp", "3g2", "f4v", "mj2"}}
	typeMOV  = Type{"video/quicktime", "a QuickTime movie", []string{"mov", "qt", "mp4", "m4v"}}
	typeMKV  = Type{"video/x-matroska", "a Matroska video", []string{"mkv", "mka", "mk3d", "webm"}}
	typeWebM = Type{"video/webm", "a WebM video", []string{"webm", "mkv"}}
	typeELF  = Type{"application/x-executable", "a Linux program", []string{"so", "o", "elf", "bin", "run", "appimage", "ko"}}
	typeEXE  = Type{"application/vnd.microsoft.portable-executable", "a Windows program", []string{"exe", "dll", "sys", "scr", "efi", "cpl", "ocx", "mui"}}
	typeSQL  = Type{"application/vnd.sqlite3", "a SQLite database", []string{"sqlite", "sqlite3", "db", "db3"}}
	typeOLE  = Type{"application/x-ole-storage", "an Office 97 file", []string{"doc", "xls", "ppt", "msg", "msi", "vsd", "pub"}}
	typeICO  = Type{"image/x-icon", "an icon", []string{"ico", "cur"}}
	typePSD  = Type{"image/vnd.adobe.photoshop", "a Photoshop file", []string{"psd", "psb"}}
)

// Sniff names the type of header, the first bytes of a file, or reports
// false when they match no type BoxBox knows for certain. Text files are not
// sniffed: their extensions say more than their bytes.
func Sniff(header []byte) (Type, bool) {
	has := func(offset int, magic string) bool {
		return len(header) >= offset+len(magic) && string(header[offset:offset+len(magic)]) == magic
	}
	switch {
	case has(0, "\xff\xd8\xff"):
		return typeJPEG, true
	case has(0, "\x89PNG\r\n\x1a\n"):
		return typePNG, true
	case has(0, "GIF87a"), has(0, "GIF89a"):
		return typeGIF, true
	case has(0, "RIFF") && has(8, "WEBP"):
		return typeWebP, true
	case has(0, "RIFF") && has(8, "WAVE"):
		return typeWAV, true
	case has(0, "RIFF") && has(8, "AVI "):
		return typeAVI, true
	case has(0, "BM") && len(header) >= 18 && binary.LittleEndian.Uint32(header[14:]) <= 124 && binary.LittleEndian.Uint32(header[14:]) >= 12:
		return typeBMP, true
	case has(0, "II*\x00"), has(0, "MM\x00*"):
		return typeTIFF, true
	case has(0, "%PDF-"):
		return typePDF, true
	case has(0, "PK\x03\x04"), has(0, "PK\x05\x06"):
		return typeZIP, true
	case has(0, "\x1f\x8b"):
		return typeGzip, true
	case has(0, "7z\xbc\xaf\x27\x1c"):
		return type7z, true
	case has(0, "Rar!\x1a\x07"):
		return typeRAR, true
	case has(0, "\xfd7zXZ\x00"):
		return typeXZ, true
	case has(0, "\x28\xb5\x2f\xfd"):
		return typeZstd, true
	case has(0, "ID3"):
		return typeMP3, true
	case has(0, "fLaC"):
		return typeFLAC, true
	case has(0, "OggS"):
		return typeOgg, true
	case has(0, "\x1a\x45\xdf\xa3"):
		if bytes.Contains(header[:min(len(header), 64)], []byte("webm")) {
			return typeWebM, true
		}
		return typeMKV, true
	case has(0, "\x7fELF"):
		return typeELF, true
	case has(0, "MZ") && len(header) >= 64:
		return typeEXE, true
	case has(0, "SQLite format 3\x00"):
		return typeSQL, true
	case has(0, "\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"):
		return typeOLE, true
	case has(0, "\x00\x00\x01\x00") && len(header) >= 6 && header[4] > 0:
		return typeICO, true
	case has(0, "8BPS"):
		return typePSD, true
	case has(4, "ftyp"):
		return sniffISOBMFF(header)
	case len(header) >= 2 && header[0] == 0xff && header[1]&0xe0 == 0xe0 && header[1]&0x06 != 0:
		return typeMP3, true
	}
	return Type{}, false
}

func sniffISOBMFF(header []byte) (Type, bool) {
	if len(header) < 12 {
		return Type{}, false
	}
	brands := []string{string(header[8:12])}
	size := int(binary.BigEndian.Uint32(header))
	for offset := 16; offset+4 <= min(size, len(header)); offset += 4 {
		brands = append(brands, string(header[offset:offset+4]))
	}
	for _, brand := range brands {
		switch brand {
		case "avif", "avis":
			return typeAVIF, true
		case "heic", "heix", "heim", "heis", "hevc", "hevx", "mif1", "msf1":
			if brands[0] != "isom" && brands[0] != "mp41" && brands[0] != "mp42" {
				return typeHEIC, true
			}
		}
	}
	if brands[0] == "qt  " {
		return typeMOV, true
	}
	return typeMP4, true
}

// Mismatch reports what a file really is when its extension claims another
// known type. Unknown extensions and text never count as a mismatch.
func Mismatch(name string, header []byte) (Type, bool) {
	ext := Extension(name)
	if ext == "" {
		return Type{}, false
	}
	detected, ok := Sniff(header)
	if !ok {
		return Type{}, false
	}
	for _, e := range detected.Extensions {
		if e == ext {
			return Type{}, false
		}
	}
	if !knownExtension(ext) {
		return Type{}, false
	}
	return detected, true
}

// knownExtension reports whether ext implies a binary type Sniff can check.
func knownExtension(ext string) bool {
	for _, t := range []Type{typeJPEG, typePNG, typeGIF, typeWebP, typeBMP, typeTIFF, typeHEIC, typeAVIF, typePDF, typeZIP, typeGzip, type7z,
		typeRAR, typeXZ, typeZstd, typeMP3, typeFLAC, typeOgg, typeWAV, typeAVI, typeMP4, typeMOV, typeMKV, typeWebM, typeEXE, typeSQL, typeOLE, typePSD} {
		for _, e := range t.Extensions {
			if e == ext {
				return true
			}
		}
	}
	return false
}

// LooksLikeText reports whether b is UTF-8 or UTF-16 text without control bytes.
func LooksLikeText(b []byte) bool {
	if bytes.HasPrefix(b, []byte{0xff, 0xfe}) || bytes.HasPrefix(b, []byte{0xfe, 0xff}) {
		return true
	}
	if bytes.IndexByte(b, 0) >= 0 {
		return false
	}
	// A multibyte character cut off at the end of the sample is fine.
	for i := 0; i < 3 && len(b) > 0 && !utf8.Valid(b); i++ {
		b = b[:len(b)-1]
	}
	if !utf8.Valid(b) {
		return false
	}
	controls := 0
	for _, c := range b {
		if c < 0x20 && c != '\n' && c != '\r' && c != '\t' && c != '\f' {
			controls++
		}
	}
	return controls*100 <= len(b)
}
