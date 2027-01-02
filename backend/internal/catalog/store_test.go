package catalog

import (
	"context"
	"database/sql"
	"errors"
	"strings"
	"testing"
	"time"
)

func entry(folder int64, rel string, dir bool, size int64, mod time.Time, kind Kind) Entry {
	name := rel[strings.LastIndex(rel, "/")+1:]
	return Entry{Folder: folder, Rel: rel, Name: name, IsDir: dir, Size: size, ModTime: mod, Inode: uint64(len(rel)) + uint64(size), Kind: kind}
}

func TestCatalogKeepsSettingsAcrossRebuildAndFindsFilesByNameTextAndMeaning(t *testing.T) {
	ctx := context.Background()
	dir := t.TempDir()
	store, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	defer store.Close()

	folder, err := store.AddFolder(ctx, "home/Pictures", "mira", true)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := store.AddFolder(ctx, "home/Pictures", "mira", true); !errors.Is(err, ErrExists) {
		t.Fatalf("a second copy of the folder: %v", err)
	}
	base := time.Date(2026, 12, 26, 14, 0, 0, 0, time.UTC)
	top, err := store.Reconcile(ctx, folder.ID, "", []Entry{
		entry(folder.ID, "Lisbon", true, 0, base, KindFolder),
		entry(folder.ID, "Rocketship Café.png", false, 10, base, KindImage),
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(top.Changed) != 1 || len(top.NewDirs) != 1 || top.NewDirs[0] != "Lisbon" {
		t.Fatalf("first listing: %+v", top)
	}
	lisbon, err := store.Reconcile(ctx, folder.ID, "Lisbon", []Entry{
		entry(folder.ID, "Lisbon/IMG_2041.jpg", false, 2041, base, KindImage),
		entry(folder.ID, "Lisbon/Receipts December.pdf", false, 99, base.Add(-time.Hour), KindPDF),
	})
	if err != nil {
		t.Fatal(err)
	}
	if len(lisbon.Changed) != 2 {
		t.Fatalf("Lisbon: %+v", lisbon)
	}
	all := []Area{{Folder: folder.ID}}

	// Names match on substrings, accents aside, and every word must appear.
	names, err := store.MatchNames(ctx, all, Words("ship cafe"), false, 10)
	if err != nil || len(names) != 1 || names[0].Name != "Rocketship Café.png" {
		t.Fatalf("trigram names: %v %+v", err, names)
	}
	names, _ = store.MatchNames(ctx, all, Words("20"), false, 10)
	if len(names) != 1 || names[0].Name != "IMG_2041.jpg" {
		t.Fatalf("a two-letter word: %+v", names)
	}

	pdf, _ := store.Lookup(ctx, folder.ID, "Lisbon/Receipts December.pdf")
	taken := time.Date(2026, 12, 20, 9, 30, 0, 0, time.UTC)
	stored, err := store.SetDetails(ctx, pdf.ID, pdf.Entry, Details{State: DetailsDone, Mime: "application/pdf", Taken: &taken},
		[]Part{{Source: SourcePDF, Page: 3, At: -1, Body: "Carris tram 28, single ticket 3.10 EUR"}})
	if err != nil || !stored {
		t.Fatalf("details: %v %v", stored, err)
	}
	stale := pdf.Entry
	stale.Size = 1
	if stored, _ := store.SetDetails(ctx, pdf.ID, stale, Details{State: DetailsDone}, nil); stored {
		t.Fatal("details read from an older version replaced the current ones")
	}
	hits, err := store.MatchText(ctx, all, Words("tram tick"), false, 10)
	if err != nil || len(hits) != 1 || hits[0].Page != 3 || !strings.Contains(hits[0].Snippet, MarkStart+"tram"+MarkEnd) {
		t.Fatalf("text: %v %+v", err, hits)
	}

	photo, _ := store.Lookup(ctx, folder.ID, "Lisbon/IMG_2041.jpg")
	if err := store.SetVectors(ctx, photo.ID, "embeddinggemma-2", []Source{SourceMedia}, []Vector{{Source: SourceMedia, At: -1, Values: []float32{0.9, 0.1, 0}}}); err != nil {
		t.Fatal(err)
	}
	if err := store.SetVectors(ctx, pdf.ID, "embeddinggemma-2", []Source{SourcePDF}, []Vector{{Source: SourcePDF, Page: 3, At: -1, Values: []float32{0, 0.2, 1}}}); err != nil {
		t.Fatal(err)
	}
	near, err := store.Nearest(ctx, all, "embeddinggemma-2", []float32{1, 0, 0}, false, 0.5, 10)
	if err != nil || len(near) != 1 || near[0].FileID != photo.ID || near[0].Score < 0.95 {
		t.Fatalf("nearest: %v %+v", err, near)
	}
	if other, _ := store.Nearest(ctx, all, "another-model", []float32{1, 0, 0}, false, 0, 10); len(other) != 0 {
		t.Fatalf("vectors of another model answered: %+v", other)
	}

	// The gallery sorts by capture time, falling back to the modified time.
	images := Query{Kinds: []Kind{KindImage, KindPDF}}
	if err := images.Validate(); err != nil {
		t.Fatal(err)
	}
	page, next, err := store.Select(ctx, all, images, nil, 2, base)
	if err != nil || len(page) != 2 || next == nil {
		t.Fatalf("first page: %v %d %v", err, len(page), next)
	}
	rest, next, err := store.Select(ctx, all, images, next, 2, base)
	if err != nil || len(rest) != 1 || next != nil || rest[0].ID != pdf.ID {
		t.Fatalf("second page: %v %+v %v", err, rest, next)
	}
	december := Query{Date: &DateRange{From: "2026-12-26", To: "2026-12-26"}}
	_ = december.Validate()
	days, _, _ := store.Select(ctx, all, december, nil, 10, base)
	if len(days) != 2 {
		t.Fatalf("one day: %+v", days)
	}
	months, err := store.Timeline(ctx, all, images, base)
	if err != nil || len(months) != 1 || months[0].Month != "2026-12" || months[0].Count != 3 {
		t.Fatalf("timeline: %v %+v", err, months)
	}
	if n, err := store.Count(ctx, all, images, base); err != nil || n != 3 {
		t.Fatalf("count: %d %v", n, err)
	}
	if n, err := store.Count(ctx, all, december, base); err != nil || n != len(days) {
		t.Fatalf("count of one day: %d %v", n, err)
	}

	// A move keeps what was read; a collection follows the path.
	collection, err := store.CreateCollection(ctx, "mira", "Trip", []string{"home/Pictures/Lisbon/IMG_2041.jpg"})
	if err != nil || collection.Count != 1 {
		t.Fatalf("collection: %v %+v", err, collection)
	}
	if err := store.Move(ctx, folder.ID, "Lisbon", "Lisboa"); err != nil {
		t.Fatal(err)
	}
	if err := store.MovePaths(ctx, "home/Pictures/Lisbon", "home/Pictures/Lisboa"); err != nil {
		t.Fatal(err)
	}
	moved, err := store.Lookup(ctx, folder.ID, "Lisboa/Receipts December.pdf")
	if err != nil || Parent(moved.Rel) != "Lisboa" || moved.Taken == nil {
		t.Fatalf("moved: %v %+v", err, moved)
	}
	children, _ := store.Children(ctx, folder.ID, "Lisboa")
	if len(children) != 2 {
		t.Fatalf("children after move: %+v", children)
	}
	paths, _ := store.CollectionPaths(ctx, "mira", collection.ID)
	if len(paths) != 1 || paths[0] != "home/Pictures/Lisboa/IMG_2041.jpg" {
		t.Fatalf("collection after move: %v", paths)
	}
	if _, err := store.CollectionPaths(ctx, "sam", collection.ID); !errors.Is(err, ErrNotFound) {
		t.Fatalf("another person read the collection: %v", err)
	}

	// A folder that vanished takes its subtree with it.
	gone, err := store.Reconcile(ctx, folder.ID, "", []Entry{entry(folder.ID, "Rocketship Café.png", false, 10, base, KindImage)})
	if err != nil || gone.Removed != 3 {
		t.Fatalf("removed folder: %v %+v", err, gone)
	}

	if err := store.SetConsent(ctx, folder.ID, "ollama|http://nas:11434", []DataKind{SendPhotos, SendText}, "mira"); err != nil {
		t.Fatal(err)
	}
	smart, err := store.CreateSmartFolder(ctx, "mira", "December photos", images)
	if err != nil {
		t.Fatal(err)
	}
	if err := store.Rebuild(); err != nil {
		t.Fatal(err)
	}
	if rows, _ := store.Children(ctx, folder.ID, ""); len(rows) != 0 {
		t.Fatalf("rebuild kept entries: %+v", rows)
	}
	folders, _ := store.Folders(ctx)
	consent, _ := store.Consent(ctx, "ollama|http://nas:11434")
	kept, err := store.SmartFolder(ctx, "mira", smart.ID)
	if len(folders) != 1 || len(consent[folder.ID]) != 2 || err != nil || kept.Name != "December photos" {
		t.Fatalf("rebuild lost settings: %+v %+v %v", folders, consent, err)
	}
	if paths, _ := store.CollectionPaths(ctx, "mira", collection.ID); len(paths) != 1 {
		t.Fatalf("rebuild lost a collection: %v", paths)
	}
}

func TestVectorEncodingKeepsRanking(t *testing.T) {
	query := Normalize([]float32{0.3, -0.2, 0.9, 0.1})
	close := encodeVector(Normalize([]float32{0.31, -0.19, 0.88, 0.12}))
	far := encodeVector(Normalize([]float32{-0.5, 0.7, 0.1, 0.2}))
	a, _ := dot(close, query)
	b, _ := dot(far, query)
	if a < 0.99 || b > a {
		t.Fatalf("close %f, far %f", a, b)
	}
	if _, ok := dot(close, query[:3]); ok {
		t.Fatal("vectors of different sizes compared")
	}
}

// The plan is the deterministic stand-in for the timeline's speed: counting
// from the table instead of the index took 513 ms at 100,000 photos.
func TestGalleryTimelineCountsFromTheIndexAlone(t *testing.T) {
	store, err := Open(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	defer store.Close()
	query, args := timelineSQL([]Area{{Folder: 1}, {Folder: 2}}, Query{Kinds: []Kind{KindImage, KindVideo}}, time.Now())
	var plan []string
	err = store.read(func(db *sql.DB) error {
		rows, err := db.Query("EXPLAIN QUERY PLAN "+query, args...)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var id, parent, unused int
			var detail string
			if err := rows.Scan(&id, &parent, &unused, &detail); err != nil {
				return err
			}
			plan = append(plan, detail)
		}
		return rows.Err()
	})
	if err != nil {
		t.Fatal(err)
	}
	joined := strings.Join(plan, "\n")
	if !strings.Contains(joined, "USING COVERING INDEX files_month") {
		t.Fatalf("the timeline reads the table:\n%s", joined)
	}
}

func TestOpenEndedModifiedFilterAndUnhiddenReset(t *testing.T) {
	ctx := context.Background()
	store, err := Open(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	defer store.Close()

	folder, err := store.AddFolder(ctx, "home", "mira", true)
	if err != nil {
		t.Fatal(err)
	}
	mod := time.Date(2026, 6, 15, 12, 0, 0, 0, time.Local)
	_, err = store.Reconcile(ctx, folder.ID, "", []Entry{
		{Folder: folder.ID, Rel: "recent.txt", Name: "recent.txt", Size: 10, ModTime: mod, Kind: KindText},
		{Folder: folder.ID, Rel: ".secret.txt", Name: ".secret.txt", Size: 10, ModTime: mod, Kind: KindText, Hidden: true},
		{Folder: folder.ID, Rel: ".vault", Name: ".vault", IsDir: true, ModTime: mod, Kind: KindFolder, Hidden: true},
	})
	if err != nil {
		t.Fatal(err)
	}
	_, err = store.Reconcile(ctx, folder.ID, ".vault", []Entry{
		{Folder: folder.ID, Rel: ".vault/inside.txt", Name: "inside.txt", Size: 10, ModTime: mod, Kind: KindText, InsideHidden: true},
	})
	if err != nil {
		t.Fatal(err)
	}

	// Open-ended modified.from and modified.to must not overflow UnixNano.
	areas := []Area{{Folder: folder.ID}}
	fromQ := Query{Modified: &DateRange{From: "2026-01-01"}}
	if err := fromQ.Validate(); err != nil {
		t.Fatal(err)
	}
	fromRows, _, err := store.Select(ctx, areas, fromQ, nil, 10, mod)
	if err != nil || len(fromRows) != 1 || fromRows[0].Rel != "recent.txt" {
		t.Fatalf("modified.from returned %+v, err=%v", fromRows, err)
	}
	toQ := Query{Modified: &DateRange{To: "2026-12-31"}}
	if err := toQ.Validate(); err != nil {
		t.Fatal(err)
	}
	toRows, _, err := store.Select(ctx, areas, toQ, nil, 10, mod)
	if err != nil || len(toRows) != 1 || toRows[0].Rel != "recent.txt" {
		t.Fatalf("modified.to returned %+v, err=%v", toRows, err)
	}

	// Mark hidden entries as skipped, then unhide them and ensure PendingDetails queues them.
	pending, err := store.PendingDetails(ctx, 10)
	if err != nil {
		t.Fatal(err)
	}
	for _, row := range pending {
		state := DetailsDone
		if row.Hidden || row.InsideHidden {
			state = DetailsSkipped
		}
		if _, err := store.SetDetails(ctx, row.ID, row.Entry, Details{State: state}, nil); err != nil {
			t.Fatal(err)
		}
	}
	// Unhide both the direct file and the parent folder.
	_, err = store.Reconcile(ctx, folder.ID, "", []Entry{
		{Folder: folder.ID, Rel: "recent.txt", Name: "recent.txt", Size: 10, ModTime: mod, Kind: KindText},
		{Folder: folder.ID, Rel: ".secret.txt", Name: ".secret.txt", Size: 10, ModTime: mod, Kind: KindText, Hidden: false},
		{Folder: folder.ID, Rel: ".vault", Name: ".vault", IsDir: true, ModTime: mod, Kind: KindFolder, Hidden: false},
	})
	if err != nil {
		t.Fatal(err)
	}
	pending, err = store.PendingDetails(ctx, 10)
	if err != nil {
		t.Fatal(err)
	}
	if len(pending) != 2 {
		t.Fatalf("expected 2 unhidden files pending details, got %d: %+v", len(pending), pending)
	}

	// Version-checked AddPartsForRow and SetVectorsForRow reject stale rows.
	stale := fromRows[0]
	stale.Size = 999
	if stored, err := store.AddPartsForRow(ctx, stale, []Source{SourceOCR}, []Part{{Source: SourceOCR, At: -1, Body: "leak"}}); err != nil || stored {
		t.Fatalf("stale AddPartsForRow = (%v, %v), want (false, nil)", stored, err)
	}
	if stored, err := store.SetVectorsForRow(ctx, stale, "m1", []Source{SourceText}, []Vector{{Source: SourceText, At: -1, Values: []float32{1, 0}}}); err != nil || stored {
		t.Fatalf("stale SetVectorsForRow = (%v, %v), want (false, nil)", stored, err)
	}
}
