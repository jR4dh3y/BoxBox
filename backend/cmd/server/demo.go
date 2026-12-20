package main

import (
	"context"
	"crypto/rand"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/handler"
	"github.com/jR4dh3y/BoxBox/backend/internal/middleware"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
	"github.com/jR4dh3y/BoxBox/backend/internal/static"
	"github.com/jR4dh3y/BoxBox/backend/internal/websocket"
	"golang.org/x/time/rate"
)

const cookieName = "__Host-boxbox-demo"
const demoDuration = 10 * time.Minute

type sandbox struct {
	root                     string
	private, public          http.Handler
	shares                   service.ShareService
	uploads                  atomic.Int64
	writes, reads, downloads *rate.Limiter
	transfers                chan struct{}
	cancel                   context.CancelFunc
	ctx                      context.Context
	stack                    *fileStack
	active                   sync.WaitGroup
}
type demoSite struct {
	mu       sync.Mutex
	sessions map[string]*sandbox
	starts   *rate.Limiter
	assets   http.Handler
	samples  string
	duration time.Duration
}

func runDemo() {
	assets, err := static.NewDemoHandler()
	if err != nil {
		log.Fatal(err)
	}
	site := &demoSite{sessions: make(map[string]*sandbox), starts: rate.NewLimiter(rate.Every(10*time.Second), 5), assets: assets, samples: "/app/samples", duration: demoDuration}
	server := http.Server{Addr: ":8080", Handler: middleware.SecurityHeaders(http.NewCrossOriginProtection().Handler(site)), ReadHeaderTimeout: 5 * time.Second, ReadTimeout: 60 * time.Second, WriteTimeout: 120 * time.Second, IdleTimeout: 45 * time.Second}
	log.Fatal(server.ListenAndServe())
}

func newSandbox(samples string, duration time.Duration) (*sandbox, error) {
	dir, err := os.MkdirTemp("", "boxbox-demo-")
	if err != nil {
		return nil, err
	}
	ready := false
	defer func() {
		if !ready {
			os.RemoveAll(dir)
		}
	}()
	data := filepath.Join(dir, "state")
	home := filepath.Join(dir, "Home")
	if err = os.Mkdir(data, 0700); err != nil {
		return nil, err
	}
	if err = os.CopyFS(home, os.DirFS(samples)); err != nil {
		return nil, err
	}
	if err = os.WriteFile(filepath.Join(home, "Welcome.txt"), []byte("Try BoxBox\n\nThis workspace and its links disappear 10 minutes after you start.\nUp to 50 MB of writes including copies. Please use sample files only.\n\nPress Space to preview a file, then use the arrow keys.\n"), 0600); err != nil {
		return nil, err
	}
	mounts := []model.MountPoint{{Name: "Home", Path: home, Kind: "drive"}}
	disk := filesystem.NewOsFS()
	files := &demoFS{FS: disk, temp: filepath.Join(dir, "chunks")}
	files.remaining.Store(demoBytes)
	hub := websocket.NewHub()
	archives := service.NewArchiveTemps()
	cfg := &model.ServerConfig{MaxUploadMB: 48, ChunkSizeMB: 2, DataDir: data, MountPoints: mounts}
	stack, err := newFileStack(files, nil, archives, mounts, hub, cfg, false, service.NewThumbnailLimit(), service.NewRecentStore(disk, data))
	if err != nil {
		return nil, err
	}
	shares := service.NewShareService(disk, service.ShareServiceConfig{DataDir: data, Mounts: func() []model.MountPoint { return mounts }, Files: func(string) (filesystem.FS, error) { return files, nil }, ArchiveTemps: archives, MaxUploadBytes: demoBytes})
	sh := handler.NewShareHandler(shares, nil, 48)
	// The recipient router can never dispatch to the owner's file API.
	public := chi.NewRouter()
	public.Route("/api/v1/share", sh.RegisterPublicRoutes)
	private := chi.NewRouter()
	private.Use(middleware.DevelopmentAuth)
	private.Route("/api/v1", func(r chi.Router) {
		r.Get("/files/stats", func(w http.ResponseWriter, r *http.Request) {
			free := uint64(max(0, files.remaining.Load()))
			used := demoBytes - free
			w.Header().Set("Content-Type", "application/json")
			json.NewEncoder(w).Encode(model.DriveStatsResponse{Drives: []model.DriveStats{{Name: "Home", Path: "Home", TotalBytes: demoBytes, FreeBytes: free, UsedBytes: used, UsedPct: float64(used) * 100 / demoBytes}}})
		})
		r.Mount("/files", stack.files)
		r.Mount("/stream", stack.stream)
		r.Mount("/search", stack.search)
		r.Mount("/jobs", stack.job)
		r.Mount("/recent", stack.recent)
		r.Mount("/empty-directories", stack.emptyDirectories)
		r.Route("/shares", sh.RegisterRoutes)
		settings := handler.NewSettingsHandler(service.NewSettingsService(disk, service.SettingsServiceConfig{DataDir: data}))
		r.Route("/settings", settings.RegisterRoutes)
		system := handler.NewSystemHandler(service.NewSystemService(), cfg.ChunkSizeMB)
		r.Get("/system/info", system.GetInfo)
		r.Get("/system/upload", system.GetUploadConfig)
		socket := handler.NewWebSocketHandler(hub, nil, nil)
		socket.SetDevMode(true)
		r.Get("/ws", socket.ServeWS)
	})
	ctx, cancel := context.WithTimeout(context.Background(), duration)
	go hub.Run(ctx)
	stack.start(ctx)
	s := &sandbox{root: dir, public: public, private: private, shares: shares, ctx: ctx, cancel: cancel, stack: stack, transfers: make(chan struct{}, 8), downloads: rate.NewLimiter(2, 12), writes: rate.NewLimiter(6, 30), reads: rate.NewLimiter(20, 80)}
	s.uploads.Store(demoBytes)
	ready = true
	return s, nil
}

func (d *demoSite) expire(id string, s *sandbox) {
	<-s.ctx.Done()
	d.mu.Lock()
	delete(d.sessions, id)
	d.mu.Unlock()
	s.active.Wait()
	s.stack.stop()
	if err := os.RemoveAll(s.root); err != nil {
		log.Print("demo cleanup failed: ", err)
	}
}

func (d *demoSite) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	path := r.URL.Path
	if path == "/health" {
		fmt.Fprint(w, "ok")
		return
	}
	if path != "/browse" && path != "/" && !strings.HasPrefix(path, "/api/") && path != "/start" {
		d.assets.ServeHTTP(w, r)
		return
	}
	w.Header().Set("Cache-Control", "private, no-store")
	if r.Header.Get("Sec-Fetch-Site") == "cross-site" && strings.HasPrefix(path, "/api/") {
		http.Error(w, "Use the demo directly", 403)
		return
	}
	cookie, _ := r.Cookie(cookieName)
	d.mu.Lock()
	var s *sandbox
	recipient := strings.HasPrefix(path, "/api/v1/share/")
	if recipient {
		token, _, _ := strings.Cut(strings.TrimPrefix(path, "/api/v1/share/"), "/")
		for _, candidate := range d.sessions {
			if _, err := candidate.shares.ResolveForRecipient(token); err == nil {
				s = candidate
				break
			}
		}
	} else if cookie != nil {
		s = d.sessions[cookie.Value]
	}
	if s != nil && s.ctx.Err() != nil {
		s = nil
	}
	if path == "/start" && r.Method == "POST" && s == nil {
		if len(d.sessions) >= 5 || !d.starts.Allow() {
			d.mu.Unlock()
			landing(w, "All demo spaces are busy. Try again in a few minutes.")
			return
		}
		var err error
		s, err = newSandbox(d.samples, d.duration)
		if err != nil {
			d.mu.Unlock()
			log.Print(err)
			http.Error(w, "Please retry later", 503)
			return
		}
		id := rand.Text()
		d.sessions[id] = s
		http.SetCookie(w, &http.Cookie{Name: cookieName, Value: id, Path: "/", HttpOnly: true, Secure: true, SameSite: http.SameSiteLaxMode, MaxAge: int(d.duration.Seconds())})
		go d.expire(id, s)
	}
	if s != nil {
		s.active.Add(1)
		defer s.active.Done()
	}
	d.mu.Unlock()
	if path == "/start" {
		http.Redirect(w, r, "/browse?path=Home", 303)
		return
	}
	if path == "/" || path == "/browse" {
		if s == nil {
			landing(w, "")
			return
		}
		d.assets.ServeHTTP(w, r)
		return
	}
	if s == nil {
		http.Error(w, "Demo or link expired", 404)
		return
	}
	if path == "/api/demo-time" {
		end, _ := s.ctx.Deadline()
		fmt.Fprint(w, time.Until(end).Milliseconds())
		return
	}
	if strings.Contains(path, "/download") || strings.Contains(path, "/archive") {
		if !s.downloads.Allow() {
			http.Error(w, "Please slow down", 429)
			return
		}
	}
	if strings.Contains(path, "/stream/") || recipient {
		select {
		case s.transfers <- struct{}{}:
			defer func() { <-s.transfers }()
		default:
			http.Error(w, "Too many transfers", 429)
			return
		}
	}
	if !s.reads.Allow() {
		http.Error(w, "Please slow down", 429)
		return
	}
	if r.Method != "GET" && r.Method != "HEAD" {
		if !s.writes.Allow() {
			http.Error(w, "Please slow down", 429)
			return
		}
		limit := int64(1 << 20)
		if strings.HasPrefix(path, "/api/v1/stream/upload/") || recipient && strings.HasSuffix(path, "/upload") {
			limit = demoBytes
			if r.ContentLength < 0 || !charge(&s.uploads, r.ContentLength) {
				http.Error(w, "Demo upload limit reached", 413)
				return
			}
		}
		r.Body = http.MaxBytesReader(w, r.Body, limit)
	}
	ctx, cancel := context.WithCancel(r.Context())
	defer cancel()
	stop := context.AfterFunc(s.ctx, cancel)
	defer stop()
	if recipient {
		s.public.ServeHTTP(w, r.WithContext(ctx))
	} else {
		s.private.ServeHTTP(w, r.WithContext(ctx))
	}
}

func landing(w http.ResponseWriter, message string) {
	w.Header().Set("Content-Type", "text/html; charset=utf-8")
	fmt.Fprintf(w, `<!doctype html><html lang="en"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Try BoxBox</title><style>
 body{margin:0;background:#101114;color:#fafafa;font:17px/1.55 system-ui;display:grid;min-height:100svh;place-items:center}main{max-width:28em;padding:2em}img{width:64px}h1{font-size:2.7em;letter-spacing:-.045em;margin:.3em 0}p{color:#bdc1cb}button{background:#a6c9ff;color:#101114;border:none;border-radius:10px;padding:.75em 1.3em;font:inherit;font-weight:600;cursor:pointer}a{color:#a6c9ff}small{display:block;margin-top:2em;color:#b0b5c3}</style>
 <main><img src="/logo-boxbox-3d.svg" alt=""><h1>Try BoxBox</h1>
 <p>Browse photos, upload a file or share a folder in your own temporary workspace.</p>
 <p>You have <b>10 minutes</b> and <b>50 MB</b> of writes, including copies. Your files and links expire together, even if you close the tab. Use sample files only.</p>
 <p role="status">%s</p><form method="post" action="/start"><button>Start private demo →</button></form>
 <small>Already have a server? <a href="https://boxbox.radhey.dev/download/">Get BoxBox</a></small></main></html>`, message)
}
