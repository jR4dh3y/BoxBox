package extract

import (
	"context"
	"fmt"
	"io"
	"slices"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/fileutil"
)

// Result is everything BoxBox reads from a file on its own, without a model.
type Result struct {
	Details catalog.Details
	Parts   []catalog.Part
	// Scanned lists pages of a PDF that have no text layer.
	Scanned []int
}

// headerSize is how much is read to recognize a file and find its headers.
const headerSize = 4096

// Read reads what the catalog keeps about a file. A file that cannot be read
// still gets its type; only errors from the reader itself are returned.
func Read(ctx context.Context, r io.ReaderAt, size int64, name string) (result Result, err error) {
	defer func() {
		if recovered := recover(); recovered != nil {
			result = Result{Details: catalog.Details{State: catalog.DetailsFailed}}
			err = fmt.Errorf("read %s: %v", name, recovered)
		}
	}()
	header := make([]byte, min(size, headerSize))
	n, err := r.ReadAt(header, 0)
	if err != nil && err != io.EOF {
		return Result{Details: catalog.Details{State: catalog.DetailsFailed}}, err
	}
	header = header[:n]
	d := catalog.Details{State: catalog.DetailsDone, Mime: fileutil.DetectMimeType(name)}
	// The contents decide the type, unless they only show the container a
	// format is built on, such as the ZIP inside a DOCX.
	if t, ok := Sniff(header); ok && (d.Mime == "" || d.Mime == "application/octet-stream" || !slices.Contains(t.Extensions, Extension(name))) {
		d.Mime = t.Mime
	}
	ext := Extension(name)
	result.Details = d
	switch KindOf(name, false) {
	case catalog.KindImage:
		photo := readPhoto(r, size, header)
		result.Details.Taken, result.Details.Width, result.Details.Height, result.Details.Camera = photo.Taken, photo.Width, photo.Height, photo.Camera
	case catalog.KindVideo, catalog.KindAudio:
		media := readMedia(r, size, header)
		result.Details.Taken, result.Details.Duration, result.Details.Width, result.Details.Height = media.Taken, media.Duration, media.Width, media.Height
		if media.Tags != "" {
			result.Parts = append(result.Parts, catalog.Part{Source: catalog.SourceTags, At: -1, Body: media.Tags})
		}
	case catalog.KindPDF:
		doc, err := readPDF(ctx, r, size)
		if err != nil {
			result.Details.State = catalog.DetailsFailed
			return result, nil
		}
		result.Parts, result.Scanned = doc.Parts, doc.Scanned
	case catalog.KindDocument:
		switch ext {
		case "csv", "tsv", "rtf":
			result.Parts = readText(r, size, ext)
		default:
			result.Parts = readOffice(r, size, ext)
		}
	case catalog.KindText:
		result.Parts = readText(r, size, ext)
	}
	return result, nil
}

func readMedia(r io.ReaderAt, size int64, header []byte) Media {
	t, ok := Sniff(header)
	if !ok {
		return Media{}
	}
	switch {
	case t.Mime == typeMP4.Mime || t.Mime == typeMOV.Mime:
		return readISOMedia(r, size)
	case t.Mime == typeMKV.Mime || t.Mime == typeWebM.Mime:
		return readMatroska(r, size)
	case t.Mime == typeMP3.Mime:
		return readID3(r, size)
	case t.Mime == typeFLAC.Mime:
		return readFLAC(r, size)
	}
	return Media{}
}
