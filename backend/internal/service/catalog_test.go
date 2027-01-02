package service

import (
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"hash/fnv"
	"image"
	"image/jpeg"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

// grants is an Authorizer where one owner sees everything and members see
// their granted virtual folders.
type grants struct {
	owner string
	roots map[string][]string
}

func (g grants) IsOwner(u string) bool { return u == g.owner }
func (g grants) CanSeePath(u, p string) bool {
	if u == g.owner {
		return true
	}
	for _, r := range g.roots[u] {
		if p == r || strings.HasPrefix(p, r+"/") {
			return true
		}
	}
	return false
}
func (g grants) CheckPath(_ context.Context, u, p, _ string, _ AccessAction) error {
	if g.CanSeePath(u, p) {
		return nil
	}
	return ErrPermissionDenied
}
func (g grants) FilterMounts(_ string, all []model.MountPoint) []model.MountPoint { return all }
func (g grants) EffectiveCapabilities(u, p string, _ bool) (model.GrantCapabilities, bool) {
	return model.GrantCapabilities{View: true, Download: true}, g.CanSeePath(u, p)
}
func (g grants) VisibleRoots(u string) (bool, []string) {
	if u == g.owner {
		return true, nil
	}
	return false, g.roots[u]
}

func eventually(t *testing.T, what string, check func() bool) {
	t.Helper()
	deadline := time.Now().Add(15 * time.Second)
	for time.Now().Before(deadline) {
		if check() {
			return
		}
		time.Sleep(50 * time.Millisecond)
	}
	t.Fatalf("timed out waiting for %s", what)
}

type countingTransport struct{ calls atomic.Int64 }

func (c *countingTransport) RoundTrip(*http.Request) (*http.Response, error) {
	c.calls.Add(1)
	return nil, os.ErrPermission
}

type catalogFixture struct {
	t       *testing.T
	home    string
	catalog *CatalogService
	authz   grants
	fs      filesystem.FS
}

func writeFile(t *testing.T, path string, data []byte, mod time.Time) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, data, 0o644); err != nil {
		t.Fatal(err)
	}
	if !mod.IsZero() {
		if err := os.Chtimes(path, mod, mod); err != nil {
			t.Fatal(err)
		}
	}
}

func newCatalogFixture(t *testing.T, transport http.RoundTripper) *catalogFixture {
	t.Helper()
	root := t.TempDir()
	home := filepath.Join(root, "home")
	var picture bytes.Buffer
	if err := jpeg.Encode(&picture, image.NewGray(image.Rect(0, 0, 32, 24)), nil); err != nil {
		t.Fatal(err)
	}
	december := time.Date(2026, 12, 26, 14, 0, 0, 0, time.Local)
	writeFile(t, filepath.Join(home, "Pictures", "Lisbon", "IMG_2041.jpg"), picture.Bytes(), december)
	writeFile(t, filepath.Join(home, "Documents", "notes.md"), []byte("Buy a 24 h ticket for tram 28 at the kiosk."), time.Time{})
	writeFile(t, filepath.Join(home, ".cache", "noise.txt"), []byte("tram"), time.Time{})
	mounts := []model.MountPoint{{Name: "home", Path: home, Kind: model.MountKindDrive}, {Name: "pictures", Path: filepath.Join(home, "Pictures"), Kind: model.MountKindPlace}}
	fsys := filesystem.NewOsFS()
	authz := grants{owner: "mira", roots: map[string][]string{"sam": {"pictures"}}}
	c, err := NewCatalogService(CatalogConfig{
		DataDir:    filepath.Join(root, "data"),
		Mounts:     func() []model.MountPoint { return mounts },
		Authorizer: authz,
		RequireOwner: func(u string) error {
			if u != "mira" {
				return ErrOwnerRequired
			}
			return nil
		},
		Files:     func(string) (filesystem.FS, error) { return fsys, nil },
		PollEvery: time.Hour,
		Transport: transport,
	})
	if err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	if err := c.Start(ctx); err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() {
		cancel()
		c.Stop()
	})
	return &catalogFixture{t: t, home: home, catalog: c, authz: authz, fs: fsys}
}

func (f *catalogFixture) ready() {
	f.t.Helper()
	eventually(f.t, "the folder to be indexed and read", func() bool {
		status, err := f.catalog.Status(context.Background(), "mira")
		if err != nil || len(status.Folders) == 0 {
			return false
		}
		for _, folder := range status.Folders {
			if folder.State.Kind != model.FolderReady || folder.Pending > 0 {
				return false
			}
		}
		return true
	})
}

func (f *catalogFixture) search(user, path, query string) *SearchOutcome {
	f.t.Helper()
	svc := NewSearchService(f.fs, SearchServiceConfig{Mounts: f.catalog.cfg.Mounts, Authorizer: f.authz, Catalog: f.catalog})
	outcome, err := svc.Find(authcontext.WithUsername(context.Background(), user), path, query)
	if err != nil {
		f.t.Fatalf("search %q as %s: %v", query, user, err)
	}
	return outcome
}

func find(outcome *SearchOutcome, path string) *model.SearchResult {
	for i := range outcome.Results {
		if outcome.Results[i].Path == path {
			return &outcome.Results[i]
		}
	}
	return nil
}

func TestCatalogSearchesFollowsChangesAndChecksAccessAsTheSearcher(t *testing.T) {
	transport := &countingTransport{}
	f := newCatalogFixture(t, transport)
	ctx := context.Background()
	if _, err := f.catalog.AddFolder(ctx, "sam", "home", new(true)); err == nil {
		t.Fatal("a member added an indexed folder")
	}
	if added, err := f.catalog.AddFolder(ctx, "mira", "home", nil); err != nil || !added.ReadContents || added.Consent == nil || added.Watch.Kind != model.WatchLive {
		t.Fatalf("a folder on a local disk: %+v %v", added, err)
	}
	if _, err := f.catalog.AddFolder(ctx, "mira", "pictures", new(true)); err == nil {
		t.Fatal("a folder inside an indexed folder was added again")
	}
	f.ready()

	// A member sees the part of an indexed folder they were granted, by their own path.
	if folders := f.catalog.LibraryFolders(f.fs, "sam"); len(folders) != 1 || folders[0].Path != "pictures" || folders[0].State.Kind != model.FolderReady {
		t.Fatalf("sam's folders: %+v", folders)
	}
	if folders := f.catalog.LibraryFolders(f.fs, "mira"); len(folders) != 1 || folders[0].Path != "home" {
		t.Fatalf("mira's folders: %+v", folders)
	}

	// Words inside a file match, with the matching passage marked.
	words := f.search("mira", "home", "tram kiosk")
	if words.Coverage != model.CoverageCatalog {
		t.Fatalf("coverage %s", words.Coverage)
	}
	notes := find(words, "home/Documents/notes.md")
	if notes == nil || notes.Match.Kind != model.MatchText {
		t.Fatalf("text match: %+v", words.Results)
	}
	marked := ""
	for _, part := range notes.Match.Snippet {
		if part.Match {
			marked += part.Text + " "
		}
	}
	if marked != "tram kiosk " {
		t.Fatalf("snippet marks %q", marked)
	}
	// The default exclusions keep caches out.
	if find(words, "home/.cache/noise.txt") != nil {
		t.Fatal("an excluded folder was indexed")
	}

	// A member granted the Pictures place sees the photo under that place.
	theirs := f.search("sam", "pictures", "IMG 2041")
	if find(theirs, "pictures/Lisbon/IMG_2041.jpg") == nil || find(theirs, "home/Pictures/Lisbon/IMG_2041.jpg") != nil {
		t.Fatalf("member results: %+v", theirs.Results)
	}
	page, err := f.catalog.Query(ctx, f.fs, "sam", catalog.Query{Kinds: []catalog.Kind{catalog.KindImage, catalog.KindText}}, "", 50)
	if err != nil || len(page.Items) != 1 || page.Items[0].Path != "pictures/Lisbon/IMG_2041.jpg" || !strings.HasPrefix(page.Items[0].Date, "2026-12-26") {
		t.Fatalf("member gallery: %v %+v", err, page.Items)
	}

	// Changes made outside BoxBox arrive through the watch.
	writeFile(t, filepath.Join(f.home, "Documents", "carris.txt"), []byte("tram 28 single ticket"), time.Time{})
	eventually(t, "a new file to be found", func() bool {
		return find(f.search("mira", "home", "single ticket"), "home/Documents/carris.txt") != nil
	})

	// A collection follows a file renamed outside BoxBox.
	picked, err := f.catalog.CreateCollection(ctx, f.fs, "mira", "Trip", []string{"home/Documents/notes.md"})
	if err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(filepath.Join(f.home, "Documents", "notes.md"), filepath.Join(f.home, "Documents", "trip-notes.md")); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the collection to follow the rename", func() bool {
		_, items, _, err := f.catalog.CollectionItems(ctx, f.fs, "mira", picked.ID)
		return err == nil && len(items) == 1 && items[0].Path == "home/Documents/trip-notes.md"
	})

	// Revoking access outside BoxBox hides the file and its words at once.
	if os.Geteuid() != 0 {
		if err := os.Chmod(filepath.Join(f.home, "Documents", "trip-notes.md"), 0); err != nil {
			t.Fatal(err)
		}
		if find(f.search("mira", "home", "kiosk"), "home/Documents/trip-notes.md") != nil {
			t.Fatal("a file the searcher cannot open was shown")
		}
		if list, _ := f.catalog.Collections(ctx, f.fs, "mira"); len(list) != 1 || list[0].Count != 1 || len(list[0].Cover) != 0 {
			t.Fatalf("a file the person cannot open is on a card: %+v", list)
		}
		_ = os.Chmod(filepath.Join(f.home, "Documents", "trip-notes.md"), 0o644)
	}

	smart, err := f.catalog.CreateSmartFolder(ctx, f.fs, "mira", "Photos", catalog.Query{Kinds: []catalog.Kind{catalog.KindImage}})
	if err != nil {
		t.Fatal(err)
	}

	// Library cards say how many match and show the first few by the person's own paths.
	if list, err := f.catalog.SmartFolders(ctx, f.fs, "mira"); err != nil || len(list) != 1 || list[0].Count != 1 || len(list[0].Cover) != 1 || list[0].Cover[0].Path != "home/Pictures/Lisbon/IMG_2041.jpg" {
		t.Fatalf("smart folder card: %+v %v", list, err)
	}
	if theirs, err := f.catalog.CreateSmartFolder(ctx, f.fs, "sam", "Photos", catalog.Query{Kinds: []catalog.Kind{catalog.KindImage}}); err != nil || theirs.Count != 1 || len(theirs.Cover) != 1 || theirs.Cover[0].Path != "pictures/Lisbon/IMG_2041.jpg" {
		t.Fatalf("a member's smart folder card: %+v %v", theirs, err)
	}
	if list, err := f.catalog.Collections(ctx, f.fs, "mira"); err != nil || len(list) != 1 || list[0].Count != 1 || len(list[0].Cover) != 1 || list[0].Cover[0].Path != "home/Documents/trip-notes.md" {
		t.Fatalf("collection card: %+v %v", list, err)
	}
	if err := f.catalog.Rebuild(ctx, "mira"); err != nil {
		t.Fatal(err)
	}
	f.ready()
	if _, items, err := f.catalog.SmartFolderItems(ctx, f.fs, "mira", smart.ID, "", 10); err != nil || len(items.Items) != 1 {
		t.Fatalf("smart folder after rebuild: %v %+v", err, items)
	}
	if _, items, _, _ := f.catalog.CollectionItems(ctx, f.fs, "mira", picked.ID); len(items) != 1 {
		t.Fatal("the collection was lost in the rebuild")
	}
	if find(f.search("mira", "home", "kiosk"), "home/Documents/trip-notes.md") == nil {
		t.Fatal("the rebuilt catalog lost the file's words")
	}

	// With processing off, nothing left this server.
	if calls := transport.calls.Load(); calls != 0 {
		t.Fatalf("%d requests left the server in local-only mode", calls)
	}
}

// fakeOllama embeds text as a bag of hashed words, with "train" counted as
// "tram", so a search can match by meaning without sharing a word.
type fakeOllama struct {
	mu       sync.Mutex
	requests int
	images   int
}

func bagOfWords(text string) []float32 {
	v := make([]float32, 64)
	for _, w := range strings.Fields(strings.ToLower(text)) {
		w = strings.Trim(w, ".,:|")
		if w == "train" {
			w = "tram"
		}
		if w == "task" || w == "search" || w == "result" || w == "query" || w == "title" || w == "text" || w == "none" || len(w) < 3 {
			continue
		}
		h := fnv.New32a()
		_, _ = h.Write([]byte(w))
		v[h.Sum32()%64]++
	}
	return v
}

func (o *fakeOllama) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	o.mu.Lock()
	o.requests++
	o.mu.Unlock()
	switch r.URL.Path {
	case "/api/tags":
		_ = json.NewEncoder(w).Encode(map[string]any{"models": []map[string]string{{"name": "embeddinggemma-2:latest"}}})
	case "/api/embed":
		var req struct {
			Input []any `json:"input"`
		}
		_ = json.NewDecoder(r.Body).Decode(&req)
		var vectors [][]float32
		for _, item := range req.Input {
			switch v := item.(type) {
			case string:
				vectors = append(vectors, bagOfWords(v))
			default:
				o.mu.Lock()
				o.images++
				o.mu.Unlock()
				vectors = append(vectors, bagOfWords("picture"))
			}
		}
		_ = json.NewEncoder(w).Encode(map[string]any{"embeddings": vectors, "prompt_eval_count": 10})
	default:
		http.NotFound(w, r)
	}
}

func TestProcessingSendsOnlyWhatEachFolderAllowsWithinTheBudget(t *testing.T) {
	server := &fakeOllama{}
	ollama := httptest.NewServer(server)
	defer ollama.Close()
	f := newCatalogFixture(t, nil)
	ctx := context.Background()
	docs, err := f.catalog.AddFolder(ctx, "mira", "home/Documents", new(true))
	if err != nil {
		t.Fatal(err)
	}
	if _, err := f.catalog.AddFolder(ctx, "mira", "pictures", new(true)); err != nil {
		t.Fatal(err)
	}
	f.ready()
	if err := f.catalog.SetProcessing(ctx, "sam", ProcessingInput{Provider: catalog.ProviderOllama, Endpoint: ollama.URL}); err == nil {
		t.Fatal("a member chose the processor")
	}
	if err := f.catalog.SetProcessing(ctx, "mira", ProcessingInput{Provider: catalog.ProviderOllama, Endpoint: ollama.URL}); err != nil {
		t.Fatal(err)
	}
	status, _ := f.catalog.ProcessingStatus(ctx, "mira")
	if status.Destination == nil || status.Destination.Kind != "this-server" || len(status.Sends) != 0 {
		t.Fatalf("before consent: %+v", status)
	}
	// Documents may send text; Pictures sends nothing.
	text := []catalog.DataKind{catalog.SendText}
	if err := f.catalog.UpdateFolder(ctx, "mira", docs.ID, CatalogFolderPatch{Consent: &text}); err != nil {
		t.Fatal(err)
	}
	eventually(t, "the document to be embedded", func() bool {
		n, _, _ := f.catalog.store.VectorCount(ctx, f.catalog.proc.vectorModel())
		return n > 0
	})
	meaning := f.search("mira", "home/Documents", "train")
	notes := find(meaning, "home/Documents/notes.md")
	if meaning.Meaning != model.MeaningOn || notes == nil || notes.Match.Kind != model.MatchMeaning {
		t.Fatalf("meaning search: %s %+v", meaning.Meaning, meaning.Results)
	}
	server.mu.Lock()
	images := server.images
	server.mu.Unlock()
	if images != 0 {
		t.Fatalf("a folder without consent sent %d images", images)
	}
	status, _ = f.catalog.ProcessingStatus(ctx, "mira")
	if len(status.Sends) != 1 || status.Sends[0].Path != "home/Documents" || status.Usage.Requests == 0 {
		t.Fatalf("after consent: %+v", status)
	}

	// The monthly limit stops every request, searches included.
	used := status.Usage.Requests
	limit := ProcessingInput{Provider: catalog.ProviderOllama, Endpoint: ollama.URL, Limit: model.ProcessingLimit{Requests: used}}
	if err := f.catalog.SetProcessing(ctx, "mira", limit); err != nil {
		t.Fatal(err)
	}
	server.mu.Lock()
	before := server.requests
	server.mu.Unlock()
	if limited := f.search("mira", "home/Documents", "kiosk train"); limited.Meaning != model.MeaningLimit {
		t.Fatalf("search past the limit: %s", limited.Meaning)
	}
	server.mu.Lock()
	after := server.requests
	server.mu.Unlock()
	if after != before {
		t.Fatalf("%d requests went out past the limit", after-before)
	}

	// Deleting what was processed withdraws consent too.
	if err := f.catalog.ForgetProcessed(ctx, "mira", docs.ID); err != nil {
		t.Fatal(err)
	}
	if n, _, _ := f.catalog.store.VectorCount(ctx, f.catalog.proc.vectorModel()); n != 0 {
		t.Fatalf("%d vectors left after deleting", n)
	}
	status, _ = f.catalog.ProcessingStatus(ctx, "mira")
	if len(status.Sends) != 0 {
		t.Fatalf("consent stayed after deleting: %+v", status.Sends)
	}
}

func TestCatalogSecurityLifecycleAndMoves(t *testing.T) {
	ctx := context.Background()

	t.Run("replaced file never returns old private text", func(t *testing.T) {
		f := newCatalogFixture(t, nil)
		if _, err := f.catalog.AddFolder(ctx, "mira", "home/Documents", new(true)); err != nil {
			t.Fatal(err)
		}
		f.ready()
		eventually(t, "initial text indexed", func() bool {
			return find(f.search("mira", "home/Documents", "kiosk"), "home/Documents/notes.md") != nil
		})
		// Pause catalog so the replacement is not rescanned before the search runs.
		if err := f.catalog.SetPaused(ctx, "mira", true); err != nil {
			t.Fatal(err)
		}
		p := filepath.Join(f.home, "Documents", "notes.md")
		if err := os.WriteFile(p, []byte("completely different replacement"), 0o644); err != nil {
			t.Fatal(err)
		}
		future := time.Now().Add(2 * time.Minute)
		_ = os.Chtimes(p, future, future)
		if hit := find(f.search("mira", "home/Documents", "kiosk"), "home/Documents/notes.md"); hit != nil {
			t.Fatalf("old private text returned after file replacement: %+v", hit)
		}
	})

	t.Run("read contents toggle reads skipped files and drops extracted text", func(t *testing.T) {
		f := newCatalogFixture(t, nil)
		folder, err := f.catalog.AddFolder(ctx, "mira", "home/Documents", new(false))
		if err != nil {
			t.Fatal(err)
		}
		f.ready()
		if find(f.search("mira", "home/Documents", "kiosk"), "home/Documents/notes.md") != nil {
			t.Fatal("contents were read while ReadContents was off")
		}
		if err := f.catalog.UpdateFolder(ctx, "mira", folder.ID, CatalogFolderPatch{ReadContents: new(true)}); err != nil {
			t.Fatal(err)
		}
		eventually(t, "turning ReadContents on indexes skipped files", func() bool {
			return find(f.search("mira", "home/Documents", "kiosk"), "home/Documents/notes.md") != nil
		})
		if err := f.catalog.UpdateFolder(ctx, "mira", folder.ID, CatalogFolderPatch{ReadContents: new(false)}); err != nil {
			t.Fatal(err)
		}
		if find(f.search("mira", "home/Documents", "kiosk"), "home/Documents/notes.md") != nil {
			t.Fatal("extracted text stayed searchable after turning ReadContents off")
		}
	})

	t.Run("removed folder consent is not inherited and symlink reads are confined", func(t *testing.T) {
		server := &fakeOllama{}
		ollama := httptest.NewServer(server)
		defer ollama.Close()
		f := newCatalogFixture(t, nil)
		if err := f.catalog.SetProcessing(ctx, "mira", ProcessingInput{Provider: catalog.ProviderOllama, Endpoint: ollama.URL}); err != nil {
			t.Fatal(err)
		}
		docs, err := f.catalog.AddFolder(ctx, "mira", "home/Documents", new(true))
		if err != nil {
			t.Fatal(err)
		}
		f.ready()
		text := []catalog.DataKind{catalog.SendText}
		if err := f.catalog.UpdateFolder(ctx, "mira", docs.ID, CatalogFolderPatch{Consent: &text}); err != nil {
			t.Fatal(err)
		}
		if err := f.catalog.RemoveFolder(ctx, "mira", docs.ID); err != nil {
			t.Fatal(err)
		}
		pics, err := f.catalog.AddFolder(ctx, "mira", "pictures", new(true))
		if err != nil {
			t.Fatal(err)
		}
		if got := f.catalog.proc.kinds(pics.ID); len(got) != 0 {
			t.Fatalf("new folder %d inherited stale consent: %v", pics.ID, got)
		}
		f.ready()
		// Swapping a cataloged file for an outside symlink must fail openRow.
		outside := filepath.Join(t.TempDir(), "secret.txt")
		if err := os.WriteFile(outside, []byte("top secret"), 0o644); err != nil {
			t.Fatal(err)
		}
		target := filepath.Join(f.home, "Pictures", "Lisbon", "IMG_2041.jpg")
		folder, _ := f.catalog.folder(pics.ID)
		row, err := f.catalog.store.Lookup(ctx, pics.ID, "Lisbon/IMG_2041.jpg")
		if err != nil {
			t.Fatal(err)
		}
		if err := os.Remove(target); err != nil {
			t.Fatal(err)
		}
		if err := os.Symlink(outside, target); err != nil {
			t.Fatal(err)
		}
		if file, _, err := folder.openRow(row); err == nil {
			_ = file.Close()
			t.Fatal("openRow followed a symlink outside the indexed folder")
		}
	})

	t.Run("collections follow batch swap without replaying and watches follow renamed folders", func(t *testing.T) {
		f := newCatalogFixture(t, nil)
		for _, name := range []string{"a.txt", "b.txt"} {
			if err := os.WriteFile(filepath.Join(f.home, "Documents", name), []byte(name), 0o644); err != nil {
				t.Fatal(err)
			}
		}
		docs, err := f.catalog.AddFolder(ctx, "mira", "home/Documents", new(true))
		if err != nil {
			t.Fatal(err)
		}
		f.ready()
		col, err := f.catalog.CreateCollection(ctx, f.fs, "mira", "Swap", []string{"home/Documents/a.txt"})
		if err != nil {
			t.Fatal(err)
		}
		files := WithFileChanges(NewFileService(f.fs, FileServiceConfig{
			MountPoints: []model.MountPoint{{Name: "home", Path: f.home}},
		}), f.catalog)
		if _, err := files.RenameBatch(ctx, []BatchRename{
			{Path: "home/Documents/a.txt", Name: "b.txt"},
			{Path: "home/Documents/b.txt", Name: "a.txt"},
		}, true); err != nil {
			t.Fatal(err)
		}
		// Let any inotify watcher events flush too, verifying no replay swaps it back.
		time.Sleep(450 * time.Millisecond)
		paths, err := f.catalog.store.CollectionPaths(ctx, "mira", col.ID)
		if err != nil || len(paths) != 1 || paths[0] != "home/Documents/b.txt" {
			t.Fatalf("collection after swap: %v %v, want [home/Documents/b.txt]", paths, err)
		}

		// Watch paths update for a renamed directory and its descendants.
		folder, _ := f.catalog.folder(docs.ID)
		folder.mu.Lock()
		folder.watches = map[int]string{10: "sub", 11: "sub/deep", 12: "other"}
		folder.watched = map[string]int{"sub": 10, "sub/deep": 11, "other": 12}
		folder.mu.Unlock()
		folder.moveWatches("sub", "renamed")
		folder.mu.Lock()
		gotWatches := map[int]string{10: folder.watches[10], 11: folder.watches[11], 12: folder.watches[12]}
		gotWatched := map[string]int{"renamed": folder.watched["renamed"], "renamed/deep": folder.watched["renamed/deep"], "other": folder.watched["other"]}
		_, oldExists := folder.watched["sub"]
		folder.mu.Unlock()
		if oldExists || gotWatches[10] != "renamed" || gotWatches[11] != "renamed/deep" || gotWatches[12] != "other" || gotWatched["renamed"] != 10 || gotWatched["renamed/deep"] != 11 {
			t.Fatalf("watches after dir rename: %v %v old=%v", gotWatches, gotWatched, oldExists)
		}
	})

	t.Run("page respects limit when unreadable rows are skipped and per-user query rate limit applies", func(t *testing.T) {
		server := &fakeOllama{}
		ollama := httptest.NewServer(server)
		defer ollama.Close()
		f := newCatalogFixture(t, nil)
		for _, name := range []string{"01.txt", "02.txt", "03.txt", "04.txt"} {
			if err := os.WriteFile(filepath.Join(f.home, "Documents", name), []byte("hello "+name), 0o644); err != nil {
				t.Fatal(err)
			}
		}
		docs, err := f.catalog.AddFolder(ctx, "mira", "home/Documents", new(true))
		if err != nil {
			t.Fatal(err)
		}
		f.ready()
		if os.Geteuid() != 0 {
			_ = os.Chmod(filepath.Join(f.home, "Documents", "01.txt"), 0)
			defer os.Chmod(filepath.Join(f.home, "Documents", "01.txt"), 0o644)
			page, err := f.catalog.Query(ctx, f.fs, "mira", catalog.Query{Scope: []string{"home/Documents"}}, "", 2)
			if err != nil {
				t.Fatal(err)
			}
			if len(page.Items) > 2 {
				t.Fatalf("page returned %d items, exceeds limit 2", len(page.Items))
			}
		}
		if err := f.catalog.SetProcessing(ctx, "mira", ProcessingInput{Provider: catalog.ProviderOllama, Endpoint: ollama.URL}); err != nil {
			t.Fatal(err)
		}
		text := []catalog.DataKind{catalog.SendText}
		if err := f.catalog.UpdateFolder(ctx, "mira", docs.ID, CatalogFolderPatch{Consent: &text}); err != nil {
			t.Fatal(err)
		}
		eventually(t, "vectors exist", func() bool {
			n, _, _ := f.catalog.store.VectorCount(ctx, f.catalog.proc.vectorModel())
			return n > 0
		})
		hitLimit := false
		for i := range 10 {
			res := f.search("mira", "home/Documents", fmt.Sprintf("distinct query %d", i))
			if res.Meaning == model.MeaningLimit {
				hitLimit = true
				break
			}
		}
		if !hitLimit {
			t.Fatal("per-user query embedding rate limit did not trigger")
		}
	})

	t.Run("move job updates collection paths and forget blocks late processor writes", func(t *testing.T) {
		f := newCatalogFixture(t, nil)
		if err := os.WriteFile(filepath.Join(f.home, "Documents", "move-me.txt"), []byte("payload"), 0o644); err != nil {
			t.Fatal(err)
		}
		if err := os.MkdirAll(filepath.Join(f.home, "Archive"), 0o755); err != nil {
			t.Fatal(err)
		}
		col, err := f.catalog.CreateCollection(ctx, f.fs, "mira", "Moved", []string{"home/Documents/move-me.txt"})
		if err != nil {
			t.Fatal(err)
		}
		jobs := NewJobService(f.fs, nil, JobServiceConfig{
			MountPoints: []model.MountPoint{{Name: "home", Path: f.home}},
			Changes:     f.catalog,
		})
		jobs.Start(ctx)
		defer jobs.Stop()
		miraCtx := authcontext.WithUsername(ctx, "mira")
		job, err := jobs.Create(miraCtx, model.JobParams{
			Type:       model.JobTypeMove,
			SourcePath: "home/Documents/move-me.txt",
			DestPath:   "home/Archive/move-me.txt",
		})
		if err != nil {
			t.Fatal(err)
		}
		eventually(t, "move job finishes", func() bool {
			current, err := jobs.Get(miraCtx, job.ID)
			return err == nil && current.State == model.JobStateCompleted
		})
		paths, err := f.catalog.store.CollectionPaths(ctx, "mira", col.ID)
		if err != nil || len(paths) != 1 || paths[0] != "home/Archive/move-me.txt" {
			t.Fatalf("collection after move job: %v %v, want [home/Archive/move-me.txt]", paths, err)
		}

		// ForgetProcessed during an in-flight embedding call must cancel it and
		// prevent late vectors from being written back.
		entered := make(chan struct{}, 1)
		release := make(chan struct{})
		var releaseOnce sync.Once
		unlock := func() { releaseOnce.Do(func() { close(release) }) }
		slow := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if r.URL.Path == "/api/embed" {
				select {
				case entered <- struct{}{}:
				default:
				}
				<-release
				_ = json.NewEncoder(w).Encode(map[string]any{"embeddings": [][]float32{bagOfWords("kiosk")}, "prompt_eval_count": 5})
				return
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"models": []map[string]string{{"name": "embeddinggemma-2:latest"}}})
		}))
		defer func() {
			unlock()
			slow.Close()
		}()
		docs, err := f.catalog.AddFolder(ctx, "mira", "home/Documents", new(true))
		if err != nil {
			t.Fatal(err)
		}
		f.ready()
		if err := f.catalog.SetProcessing(ctx, "mira", ProcessingInput{Provider: catalog.ProviderOllama, Endpoint: slow.URL}); err != nil {
			t.Fatal(err)
		}
		text := []catalog.DataKind{catalog.SendText}
		if err := f.catalog.UpdateFolder(ctx, "mira", docs.ID, CatalogFolderPatch{Consent: &text}); err != nil {
			t.Fatal(err)
		}
		select {
		case <-entered:
		case <-time.After(10 * time.Second):
			t.Fatal("processor never started embedding")
		}
		if err := f.catalog.ForgetProcessed(ctx, "mira", docs.ID); err != nil {
			t.Fatal(err)
		}
		unlock()
		time.Sleep(200 * time.Millisecond)
		if n, _, _ := f.catalog.store.VectorCount(ctx, f.catalog.proc.vectorModel()); n != 0 {
			t.Fatalf("late embedding wrote %d vectors after ForgetProcessed", n)
		}
	})

	t.Run("rebuild drains processor, pause cancels active batch, and model restart requeues", func(t *testing.T) {
		dataDir := t.TempDir()
		home := t.TempDir()
		if err := os.MkdirAll(filepath.Join(home, "Docs"), 0o755); err != nil {
			t.Fatal(err)
		}
		if err := os.WriteFile(filepath.Join(home, "Docs", "secret.txt"), []byte("confidential draft"), 0o644); err != nil {
			t.Fatal(err)
		}
		fsys := filesystem.NewOsFS()
		mounts := []model.MountPoint{{Name: "home", Path: home}}

		var embedCalls atomic.Int32
		entered := make(chan struct{}, 1)
		canceled := make(chan struct{}, 1)
		srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if r.URL.Path == "/api/embed" {
				var req struct {
					Input []string `json:"input"`
				}
				_ = json.NewDecoder(r.Body).Decode(&req)
				n := embedCalls.Add(1)
				if n == 1 {
					select {
					case entered <- struct{}{}:
					default:
					}
					<-r.Context().Done()
					select {
					case canceled <- struct{}{}:
					default:
					}
					return
				}
				vecs := make([][]float32, len(req.Input))
				for i := range req.Input {
					vecs[i] = bagOfWords(req.Input[i])
				}
				_ = json.NewEncoder(w).Encode(map[string]any{"embeddings": vecs, "prompt_eval_count": 5})
				return
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"models": []map[string]string{{"name": "model-a"}, {"name": "model-b"}}})
		}))
		defer srv.Close()

		startSvc := func(embedModel string) *CatalogService {
			svc, err := NewCatalogService(CatalogConfig{
				DataDir:      dataDir,
				Mounts:       func() []model.MountPoint { return mounts },
				RequireOwner: func(user string) error { return nil },
				Files:        func(string) (filesystem.FS, error) { return fsys, nil },
				PollEvery:    time.Hour,
				Processing: model.ProcessingConfig{
					Source:     model.ConfigSourceYAML,
					Provider:   string(catalog.ProviderOllama),
					Endpoint:   srv.URL,
					EmbedModel: embedModel,
				},
			})
			if err != nil {
				t.Fatal(err)
			}
			if err := svc.Start(ctx); err != nil {
				t.Fatal(err)
			}
			return svc
		}

		svc := startSvc("model-a")
		docs, err := svc.AddFolder(ctx, "mira", "home/Docs", new(true))
		if err != nil {
			t.Fatal(err)
		}
		eventually(t, "initial scan done", func() bool {
			rows, _ := svc.store.FolderFiles(ctx, docs.ID, 0, 10)
			return len(rows) == 1
		})
		text := []catalog.DataKind{catalog.SendText}
		if err := svc.UpdateFolder(ctx, "mira", docs.ID, CatalogFolderPatch{Consent: &text}); err != nil {
			t.Fatal(err)
		}
		select {
		case <-entered:
		case <-time.After(10 * time.Second):
			t.Fatal("processor did not start first embed call")
		}
		// SetPaused(true) cancels the active request immediately.
		if err := svc.SetPaused(ctx, "mira", true); err != nil {
			t.Fatal(err)
		}
		select {
		case <-canceled:
		case <-time.After(5 * time.Second):
			t.Fatal("SetPaused(true) did not cancel active processor call")
		}
		if err := svc.SetPaused(ctx, "mira", false); err != nil {
			t.Fatal(err)
		}
		eventually(t, "model-a vectors stored", func() bool {
			n, _, _ := svc.store.VectorCount(ctx, svc.proc.vectorModel())
			return n > 0
		})
		// Rebuild cancels/drains cleanly and re-indexes.
		if err := svc.Rebuild(ctx, "mira"); err != nil {
			t.Fatal(err)
		}
		eventually(t, "model-a vectors rebuilt", func() bool {
			n, _, _ := svc.store.VectorCount(ctx, svc.proc.vectorModel())
			return n > 0
		})
		svc.Stop()

		// Restart with a different configured embed_model and verify existing files are re-embedded.
		svc2 := startSvc("model-b")
		eventually(t, "model-b vectors stored after restart", func() bool {
			n, _, _ := svc2.store.VectorCount(ctx, svc2.proc.vectorModel())
			return n > 0
		})
		svc2.Stop()

		// Switching to a new processor address before granting consent must not
		// stamp unapproved folders as done; granting consent later processes them.
		var srv2Calls atomic.Int32
		srv2 := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if r.URL.Path == "/api/embed" {
				srv2Calls.Add(1)
				var req struct {
					Input []string `json:"input"`
				}
				_ = json.NewDecoder(r.Body).Decode(&req)
				vecs := make([][]float32, len(req.Input))
				for i := range req.Input {
					vecs[i] = bagOfWords(req.Input[i])
				}
				_ = json.NewEncoder(w).Encode(map[string]any{"embeddings": vecs, "prompt_eval_count": 5})
				return
			}
			_ = json.NewEncoder(w).Encode(map[string]any{"models": []map[string]string{{"name": "model-c"}}})
		}))
		defer srv2.Close()

		svc3, err := NewCatalogService(CatalogConfig{
			DataDir:      dataDir,
			Mounts:       func() []model.MountPoint { return mounts },
			RequireOwner: func(user string) error { return nil },
			Files:        func(string) (filesystem.FS, error) { return fsys, nil },
			PollEvery:    time.Hour,
			Processing: model.ProcessingConfig{
				Source:     model.ConfigSourceYAML,
				Provider:   string(catalog.ProviderOllama),
				Endpoint:   srv2.URL,
				EmbedModel: "model-c",
			},
		})
		if err != nil {
			t.Fatal(err)
		}
		if err := svc3.Start(ctx); err != nil {
			t.Fatal(err)
		}
		defer svc3.Stop()
		// Wait briefly for syncModelSettings on startup while folder lacks consent for srv2.
		time.Sleep(150 * time.Millisecond)
		if srv2Calls.Load() != 0 {
			t.Fatalf("unconsented processor received %d calls", srv2Calls.Load())
		}
		if err := svc3.UpdateFolder(ctx, "mira", docs.ID, CatalogFolderPatch{Consent: &text}); err != nil {
			t.Fatal(err)
		}
		eventually(t, "model-c vectors stored after granting consent on new processor", func() bool {
			n, _, _ := svc3.store.VectorCount(ctx, svc3.proc.vectorModel())
			return n > 0
		})
	})
}
