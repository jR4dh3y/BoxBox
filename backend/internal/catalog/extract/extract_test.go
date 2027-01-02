package extract

import (
	"archive/zip"
	"bytes"
	"context"
	"encoding/binary"
	"fmt"
	"image"
	"image/jpeg"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
)

// exifJPEG builds a JPEG whose EXIF names a camera, a capture time and a
// quarter turn, the way phones write portrait photos.
func exifJPEG(t *testing.T) []byte {
	t.Helper()
	var picture bytes.Buffer
	if err := jpeg.Encode(&picture, image.NewGray(image.Rect(0, 0, 40, 30)), nil); err != nil {
		t.Fatal(err)
	}
	le := binary.LittleEndian
	var tiff bytes.Buffer
	tiff.WriteString("II*\x00")
	_ = binary.Write(&tiff, le, uint32(8))
	// IFD0 at 8: Make, Model, Orientation, ExifIFD pointer.
	entries := 4
	ifd0End := 8 + 2 + entries*12 + 4
	makeAt, modelAt := ifd0End, ifd0End+8
	exifAt := modelAt + 12
	_ = binary.Write(&tiff, le, uint16(entries))
	entry := func(tag, kind uint16, count, value uint32) {
		_ = binary.Write(&tiff, le, tag)
		_ = binary.Write(&tiff, le, kind)
		_ = binary.Write(&tiff, le, count)
		_ = binary.Write(&tiff, le, value)
	}
	entry(0x010f, 2, 7, uint32(makeAt))
	entry(0x0110, 2, 9, uint32(modelAt))
	entry(0x0112, 3, 1, 6)
	entry(0x8769, 4, 1, uint32(exifAt))
	_ = binary.Write(&tiff, le, uint32(0))
	tiff.WriteString("Google\x00\x00")
	tiff.WriteString("Pixel 9\x00\x00\x00\x00\x00")
	// Exif IFD: DateTimeOriginal and the pixel size.
	dateAt := exifAt + 2 + 3*12 + 4
	_ = binary.Write(&tiff, le, uint16(3))
	entry(0x9003, 2, 20, uint32(dateAt))
	entry(0xa002, 4, 1, 4000)
	entry(0xa003, 4, 1, 3000)
	_ = binary.Write(&tiff, le, uint32(0))
	tiff.WriteString("2026:12:26 14:03:11\x00")

	app1 := append([]byte("Exif\x00\x00"), tiff.Bytes()...)
	var out bytes.Buffer
	out.Write(picture.Bytes()[:2])
	out.Write([]byte{0xff, 0xe1})
	_ = binary.Write(&out, binary.BigEndian, uint16(len(app1)+2))
	out.Write(app1)
	out.Write(picture.Bytes()[2:])
	return out.Bytes()
}

// minimalPDF writes a two-page PDF: one page of text, one with none.
func minimalPDF() []byte {
	objects := []string{
		"<< /Type /Catalog /Pages 2 0 R >>",
		"<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>",
		"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
		"",
		"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
		"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 7 0 R >>",
		"",
	}
	stream := func(content string) string {
		return fmt.Sprintf("<< /Length %d >>\nstream\n%s\nendstream", len(content), content)
	}
	objects[3] = stream("BT /F1 12 Tf 20 150 Td (Carris tram 28) Tj 0 -16 Td (single ticket 3.10 EUR) Tj ET")
	objects[6] = stream("0 0 1 rg 10 10 100 100 re f")
	var b bytes.Buffer
	b.WriteString("%PDF-1.4\n")
	offsets := make([]int, len(objects))
	for i, o := range objects {
		offsets[i] = b.Len()
		fmt.Fprintf(&b, "%d 0 obj\n%s\nendobj\n", i+1, o)
	}
	xref := b.Len()
	fmt.Fprintf(&b, "xref\n0 %d\n0000000000 65535 f \n", len(objects)+1)
	for _, offset := range offsets {
		fmt.Fprintf(&b, "%010d 00000 n \n", offset)
	}
	fmt.Fprintf(&b, "trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n", len(objects)+1, xref)
	return b.Bytes()
}

func docx(t *testing.T) []byte {
	var b bytes.Buffer
	w := zip.NewWriter(&b)
	f, _ := w.Create("word/document.xml")
	_, _ = f.Write([]byte(`<w:document xmlns:w="w"><w:body><w:p><w:r><w:t>Lease agreement</w:t></w:r></w:p><w:p><w:r><w:t>Policy number</w:t><w:tab/><w:t>AB-1234</w:t></w:r></w:p></w:body></w:document>`))
	if err := w.Close(); err != nil {
		t.Fatal(err)
	}
	return b.Bytes()
}

func read(t *testing.T, name string, data []byte) Result {
	t.Helper()
	result, err := Read(context.Background(), bytes.NewReader(data), int64(len(data)), name)
	if err != nil {
		t.Fatalf("%s: %v", name, err)
	}
	return result
}

func file(t *testing.T, name string) []byte {
	t.Helper()
	data, err := os.ReadFile("testdata/" + name)
	if err != nil {
		t.Fatal(err)
	}
	return data
}

func text(parts []catalog.Part) string {
	var all []string
	for _, p := range parts {
		all = append(all, p.Body)
	}
	return strings.Join(all, " | ")
}

func TestReadsCaptureDatesSizesAndWords(t *testing.T) {
	photo := read(t, "IMG_2041.jpg", exifJPEG(t))
	if photo.Details.Taken == nil || !photo.Details.Taken.Equal(time.Date(2026, 12, 26, 14, 3, 11, 0, time.UTC)) {
		t.Errorf("photo taken: %v", photo.Details.Taken)
	}
	// Orientation 6 turns a 4000 by 3000 sensor image upright.
	if photo.Details.Width != 3000 || photo.Details.Height != 4000 || photo.Details.Camera != "Google Pixel 9" || photo.Details.Mime != "image/jpeg" {
		t.Errorf("photo: %+v", photo.Details)
	}

	clip := read(t, "clip.mp4", file(t, "clip.mp4"))
	if clip.Details.Taken == nil || clip.Details.Taken.Year() != 2026 || clip.Details.Width != 64 || clip.Details.Height != 48 || clip.Details.Duration < time.Second {
		t.Errorf("mp4: %+v %v", clip.Details, clip.Details.Taken)
	}
	webm := read(t, "clip.webm", file(t, "clip.webm"))
	if webm.Details.Width != 48 || webm.Details.Height != 64 || webm.Details.Duration <= 0 {
		t.Errorf("webm: %+v", webm.Details)
	}
	song := read(t, "song.mp3", file(t, "song.mp3"))
	if got := text(song.Parts); got != "Tram bells Lisbon Field Recordings" {
		t.Errorf("mp3 tags: %q", got)
	}
	tune := read(t, "tune.flac", file(t, "tune.flac"))
	if got := text(tune.Parts); got != "Harbour Coast" || tune.Details.Duration != 3*time.Second {
		t.Errorf("flac: %q %v", got, tune.Details.Duration)
	}

	doc := read(t, "Receipts.pdf", minimalPDF())
	if len(doc.Parts) != 1 || doc.Parts[0].Page != 1 || doc.Parts[0].Body != "Carris tram 28\nsingle ticket 3.10 EUR" {
		t.Errorf("pdf parts: %+v", doc.Parts)
	}
	if len(doc.Scanned) != 1 || doc.Scanned[0] != 2 {
		t.Errorf("a page without text: %v", doc.Scanned)
	}

	word := read(t, "Lease.docx", docx(t))
	if got := text(word.Parts); got != "Lease agreement\nPolicy number AB-1234" {
		t.Errorf("docx: %q", got)
	}
	if word.Details.Mime == "application/zip" {
		t.Error("a DOCX was called a ZIP")
	}

	notes := read(t, "notes.md", []byte("Buy a 24 h ticket for tram 28.\n\n\nAt the kiosk."))
	if got := text(notes.Parts); got != "Buy a 24 h ticket for tram 28.\nAt the kiosk." {
		t.Errorf("text: %q", got)
	}
	if binary := read(t, "notes.txt", []byte{0, 1, 2, 3, 'a', 0}); len(binary.Parts) != 0 {
		t.Errorf("a binary file read as text: %+v", binary.Parts)
	}
}

func TestBrokenFilesNeverPanic(t *testing.T) {
	inputs := map[string][]byte{
		"a.jpg":  {0xff, 0xd8, 0xff, 0xe1, 0xff, 0xff, 'E', 'x', 'i', 'f', 0, 0, 'I', 'I', '*', 0, 0xff, 0xff, 0xff, 0x7f},
		"b.pdf":  []byte("%PDF-1.4\n1 0 obj << /Kids [9 0 R] >> endobj\ntrailer << /Root 1 0 R >>\nstartxref\n0\n%%EOF"),
		"c.mp4":  {0, 0, 0, 8, 'f', 't', 'y', 'p', 0, 0, 0, 1, 'm', 'o', 'o', 'v', 0xff},
		"d.docx": []byte("PK\x03\x04garbage"),
		"e.mkv":  {0x1a, 0x45, 0xdf, 0xa3, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x18, 0x53, 0x80, 0x67, 0xff},
		"f.heic": {0, 0, 0, 16, 'f', 't', 'y', 'p', 'h', 'e', 'i', 'c', 0, 0, 0, 0, 0, 0, 0, 12, 'm', 'e', 't', 'a', 0, 0, 0, 0},
	}
	for name, data := range inputs {
		for cut := 0; cut <= len(data); cut++ {
			_, _ = Read(context.Background(), bytes.NewReader(data[:cut]), int64(cut), name)
		}
	}
}

func TestMismatchedExtensions(t *testing.T) {
	jpegBytes := exifJPEG(t)
	cases := []struct {
		name     string
		header   []byte
		mismatch string
	}{
		{"IMG_2044.png", jpegBytes, "a JPEG image"},
		{"photo.jpeg", jpegBytes, ""},
		{"report.docx", minimalPDF(), "a PDF"},
		{"report.docx", docx(t), ""},
		{"notes.txt", jpegBytes, ""},
		{"README", jpegBytes, ""},
		{"clip.mov", file(t, "clip.mp4"), ""},
		{"clip.mkv", file(t, "clip.webm"), ""},
		{"song.flac", file(t, "song.mp3"), "an MP3"},
	}
	for _, c := range cases {
		got, mismatch := Mismatch(c.name, c.header)
		if mismatch != (c.mismatch != "") || got.Name != c.mismatch {
			t.Errorf("%s: %v %q, want %q", c.name, mismatch, got.Name, c.mismatch)
		}
	}
}

func TestPDFSinglePageGlyphsAndSlidesRespectTextBudget(t *testing.T) {
	// A single PDF page with far more characters than maxPageGlyphs stops
	// inside pageText instead of unboundedly growing glyphs.
	var content strings.Builder
	content.WriteString("BT /F1 12 Tf 10 10 Td ")
	chunk := "(" + strings.Repeat("A", 1000) + ") Tj "
	for range 300 {
		content.WriteString(chunk)
	}
	content.WriteString("ET")
	objects := []string{
		"<< /Type /Catalog /Pages 2 0 R >>",
		"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
		"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
		fmt.Sprintf("<< /Length %d >>\nstream\n%s\nendstream", content.Len(), content.String()),
		"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
	}
	var pdfBuf bytes.Buffer
	pdfBuf.WriteString("%PDF-1.4\n")
	offsets := make([]int, len(objects))
	for i, o := range objects {
		offsets[i] = pdfBuf.Len()
		fmt.Fprintf(&pdfBuf, "%d 0 obj\n%s\nendobj\n", i+1, o)
	}
	xref := pdfBuf.Len()
	fmt.Fprintf(&pdfBuf, "xref\n0 %d\n0000000000 65535 f \n", len(objects)+1)
	for _, off := range offsets {
		fmt.Fprintf(&pdfBuf, "%010d 00000 n \n", off)
	}
	fmt.Fprintf(&pdfBuf, "trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n", len(objects)+1, xref)
	doc := read(t, "huge.pdf", pdfBuf.Bytes())
	totalPDF := 0
	for _, p := range doc.Parts {
		totalPDF += len(p.Body)
	}
	if totalPDF == 0 || totalPDF > maxPageGlyphs {
		t.Fatalf("PDF extracted %d bytes, want in (0, %d]", totalPDF, maxPageGlyphs)
	}

	// PowerPoint slides share one cumulative maxFileText budget.
	var pptxBuf bytes.Buffer
	zw := zip.NewWriter(&pptxBuf)
	slideBody := "<p:sld xmlns:p=\"p\" xmlns:a=\"a\"><a:p><a:t>" + strings.Repeat("slideword ", 60_000) + "</a:t></a:p></p:sld>"
	for i := 1; i <= 6; i++ {
		w, _ := zw.Create(fmt.Sprintf("ppt/slides/slide%d.xml", i))
		_, _ = w.Write([]byte(slideBody))
	}
	if err := zw.Close(); err != nil {
		t.Fatal(err)
	}
	slides := read(t, "deck.pptx", pptxBuf.Bytes())
	totalSlides := 0
	for _, p := range slides.Parts {
		totalSlides += len(p.Body)
	}
	if totalSlides == 0 || totalSlides > maxFileText {
		t.Fatalf("PPTX extracted %d bytes across slides, want in (0, %d]", totalSlides, maxFileText)
	}
}
