package extract

import (
	"context"
	"fmt"
	"io"
	"math"
	"sort"
	"strings"

	"github.com/ledongthuc/pdf"
	"golang.org/x/text/unicode/norm"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
)

const (
	maxPDFBytes = 512 << 20
	maxPDFPages = 2000
	// maxPageGlyphs and maxPageOps bound one page so a compressed content stream
	// cannot exhaust memory or CPU before the per-file text limit runs.
	maxPageGlyphs = 250_000
	maxPageOps    = 2_000_000
	maxStateDepth = 256
)

type pdfStop struct{ err error }

// PDF is what reading a PDF's text layer found.
type PDF struct {
	Pages int
	Parts []catalog.Part
	// Scanned lists pages without usable text: scans, or fonts that map no
	// characters. A reading model can still find their words.
	Scanned []int
}

// readPDF reads each page's text, rebuilding spaces and lines from where the
// characters sit, since PDFs place glyphs rather than words.
func readPDF(ctx context.Context, r io.ReaderAt, size int64) (result PDF, err error) {
	defer func() {
		if recovered := recover(); recovered != nil {
			err = fmt.Errorf("unreadable PDF: %v", recovered)
		}
	}()
	if size > maxPDFBytes {
		return result, fmt.Errorf("PDF larger than %d MB", maxPDFBytes>>20)
	}
	reader, err := pdf.NewReader(r, size)
	if err != nil {
		return result, err
	}
	result.Pages = reader.NumPage()
	total := 0
	for i := 1; i <= result.Pages && i <= maxPDFPages; i++ {
		if ctx.Err() != nil {
			return result, ctx.Err()
		}
		remaining := maxFileText - total
		if remaining <= 0 {
			break
		}
		raw, truncated, err := pageText(ctx, reader.Page(i), remaining)
		if err != nil {
			return result, err
		}
		// NFKC turns ligatures such as "ﬁ" back into letters a search can match.
		text := norm.NFKC.String(raw)
		if !usable(text) {
			if !truncated {
				result.Scanned = append(result.Scanned, i)
			}
			continue
		}
		if len(text) > remaining {
			text = strings.ToValidUTF8(text[:remaining], "")
			truncated = true
		}
		total += len(text)
		result.Parts = append(result.Parts, chunks(text, catalog.SourcePDF, i)...)
		if truncated || total >= maxFileText {
			break
		}
	}
	return result, nil
}

// affine is a PDF transformation matrix [a b c d e f].
type affine [6]float64

var identity = affine{1, 0, 0, 1, 0, 0}

// then returns m followed by n.
func (m affine) then(n affine) affine {
	return affine{
		m[0]*n[0] + m[1]*n[2], m[0]*n[1] + m[1]*n[3],
		m[2]*n[0] + m[3]*n[2], m[2]*n[1] + m[3]*n[3],
		m[4]*n[0] + m[5]*n[2] + n[4], m[4]*n[1] + m[5]*n[3] + n[5],
	}
}

func translate(x, y float64) affine { return affine{1, 0, 0, 1, x, y} }

type glyph struct {
	x, y, width, size float64
	text              string
}

// font caches what the text operators need from a font. The library looks
// a font's widths up again for every character, which costs a decompression
// per character in PDFs that pack objects into streams.
type font struct {
	encoder pdf.TextEncoding
	first   int
	widths  []float64
}

func (f *font) width(code int) float64 {
	if f == nil || code < f.first || code-f.first >= len(f.widths) {
		return 0
	}
	return f.widths[code-f.first]
}

type textState struct {
	ctm, tm, tlm               affine
	font                       *font
	size, charSpace, wordSpace float64
	scale, leading, rise       float64
}

// pageText interprets the page's text operators. This follows the text model
// of github.com/ledongthuc/pdf's Page.Content (BSD-3-Clause), with fonts
// cached per page and hard bounds on glyphs, bytes and operators.
func pageText(ctx context.Context, page pdf.Page, maxBytes int) (text string, truncated bool, err error) {
	var glyphs []glyph
	defer func() {
		if recovered := recover(); recovered != nil {
			if stop, ok := recovered.(pdfStop); ok {
				if stop.err != nil {
					text, err = "", stop.err
					return
				}
				truncated = true
				text = layout(glyphs)
				return
			}
			text = ""
		}
	}()
	if maxBytes <= 0 || page.V.IsNull() || page.V.Key("Contents").Kind() == pdf.Null {
		return "", false, nil
	}
	maxGlyphs := min(maxBytes, maxPageGlyphs)
	fonts := map[string]*font{}
	lookup := func(name string) *font {
		if f, ok := fonts[name]; ok {
			return f
		}
		resource := page.Font(name)
		f := &font{encoder: resource.Encoder(), first: resource.FirstChar(), widths: resource.Widths()}
		fonts[name] = f
		return f
	}
	g := textState{ctm: identity, tm: identity, tlm: identity, scale: 1}
	var saved []textState
	bytes := 0
	ops := 0
	show := func(s string) {
		if g.font == nil || s == "" {
			return
		}
		// Bound raw input before decoding so one huge string cannot allocate gigabytes.
		if limit := (maxGlyphs - len(glyphs)) * 4; limit <= 0 {
			panic(pdfStop{})
		} else if len(s) > limit {
			s = s[:limit]
			defer func() { panic(pdfStop{}) }()
		}
		decoded := []rune(g.font.encoder.Decode(s))
		for i, ch := range decoded {
			chStr := string(ch)
			if len(glyphs) >= maxGlyphs || bytes+len(chStr) > maxBytes {
				panic(pdfStop{})
			}
			var w0 float64
			if i < len(s) {
				w0 = g.font.width(int(s[i]))
			}
			trm := affine{g.size * g.scale, 0, 0, g.size, 0, g.rise}.then(g.tm).then(g.ctm)
			glyphs = append(glyphs, glyph{x: trm[4], y: trm[5], width: w0 / 1000 * trm[0], size: trm[0], text: chStr})
			bytes += len(chStr)
			tx := (w0/1000*g.size + g.charSpace) * g.scale
			if ch == ' ' {
				tx += g.wordSpace * g.scale
			}
			g.tm = translate(tx, 0).then(g.tm)
		}
	}
	number := func(args []pdf.Value, i int) float64 {
		if i < len(args) {
			return args[i].Float64()
		}
		return 0
	}
	matrix := func(args []pdf.Value) affine {
		var m affine
		for i := range m {
			m[i] = number(args, i)
		}
		return m
	}
	nextLine := func() {
		g.tlm = translate(0, -g.leading).then(g.tlm)
		g.tm = g.tlm
	}
	pdf.Interpret(page.V.Key("Contents"), func(stack *pdf.Stack, op string) {
		ops++
		if ops > maxPageOps {
			panic(pdfStop{})
		}
		if ops&1023 == 0 && ctx.Err() != nil {
			panic(pdfStop{err: ctx.Err()})
		}
		args := make([]pdf.Value, stack.Len())
		for i := len(args) - 1; i >= 0; i-- {
			args[i] = stack.Pop()
		}
		switch op {
		case "cm":
			g.ctm = matrix(args).then(g.ctm)
		case "q":
			if len(saved) < maxStateDepth {
				saved = append(saved, g)
			}
		case "Q":
			if n := len(saved) - 1; n >= 0 {
				g, saved = saved[n], saved[:n]
			}
		case "BT":
			g.tm, g.tlm = identity, identity
		case "Tc":
			g.charSpace = number(args, 0)
		case "Tw":
			g.wordSpace = number(args, 0)
		case "Tz":
			g.scale = number(args, 0) / 100
		case "TL":
			g.leading = number(args, 0)
		case "Ts":
			g.rise = number(args, 0)
		case "Tf":
			if len(args) == 2 {
				g.font = lookup(args[0].Name())
				g.size = args[1].Float64()
			}
		case "TD":
			g.leading = -number(args, 1)
			fallthrough
		case "Td":
			g.tlm = translate(number(args, 0), number(args, 1)).then(g.tlm)
			g.tm = g.tlm
		case "Tm":
			g.tm = matrix(args)
			g.tlm = g.tm
		case "T*":
			nextLine()
		case "Tj":
			if len(args) == 1 {
				show(args[0].RawString())
			}
		case "'":
			nextLine()
			if len(args) == 1 {
				show(args[0].RawString())
			}
		case "\"":
			if len(args) == 3 {
				g.wordSpace, g.charSpace = args[0].Float64(), args[1].Float64()
				nextLine()
				show(args[2].RawString())
			}
		case "TJ":
			if len(args) != 1 {
				return
			}
			for i := 0; i < args[0].Len(); i++ {
				if i&1023 == 0 && ctx.Err() != nil {
					panic(pdfStop{err: ctx.Err()})
				}
				item := args[0].Index(i)
				if item.Kind() == pdf.String {
					show(item.RawString())
				} else {
					g.tm = translate(-item.Float64()/1000*g.size*g.scale, 0).then(g.tm)
				}
			}
		}
	})
	return layout(glyphs), false, nil
}

// layout orders glyphs into lines from the top of the page and puts a space
// where the gap between two glyphs is wider than a thin space.
func layout(glyphs []glyph) string {
	sort.SliceStable(glyphs, func(i, j int) bool {
		if math.Abs(glyphs[i].y-glyphs[j].y) > 2 {
			return glyphs[i].y > glyphs[j].y
		}
		return glyphs[i].x < glyphs[j].x
	})
	var b strings.Builder
	var lastY, lastEnd float64
	for i, g := range glyphs {
		switch {
		case i == 0:
		case math.Abs(g.y-lastY) > 2:
			b.WriteByte('\n')
		case g.x-lastEnd > math.Abs(g.size)*0.15 && g.text != " ":
			b.WriteByte(' ')
		}
		b.WriteString(g.text)
		lastY, lastEnd = g.y, g.x+g.width
	}
	return b.String()
}
