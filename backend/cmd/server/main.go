// Package main provides the entry point for the BoxBox server.
package main

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"os/signal"
	"path/filepath"
	"slices"
	"syscall"
	"time"

	"github.com/go-chi/chi/v5"
	chimiddleware "github.com/go-chi/chi/v5/middleware"
	"github.com/rs/zerolog"
	"github.com/rs/zerolog/log"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/handler"
	"github.com/jR4dh3y/BoxBox/backend/internal/middleware"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/nas"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
	"github.com/jR4dh3y/BoxBox/backend/internal/static"
	"github.com/jR4dh3y/BoxBox/backend/internal/websocket"
)

func main() {
	// Parse command line flags
	flag.CommandLine.Init(os.Args[0], flag.ContinueOnError)
	configPath := flag.String("config", "", "Path to configuration file")
	devMode := flag.Bool("dev", false, "Run locally without authentication (forces host to 127.0.0.1)")
	desktopMode := flag.Bool("desktop", false, "Run a private loopback server for the desktop app")
	nasAPI := flag.Bool(nas.APIFlag, false, "Internal: run as the NAS-mode API under the supervisor")
	nasWorker := flag.Bool(nas.WorkerFlag, false, "Internal: run as a NAS-mode file worker")
	printInit := flag.Bool("print-init", false, "Internal: print the container init mode and data directory and exit")
	if err := flag.CommandLine.Parse(os.Args[1:]); err != nil {
		if errors.Is(err, flag.ErrHelp) {
			if *printInit {
				fmt.Println("help")
			}
			return
		}
		os.Exit(2)
	}

	// A worker reads no config and no environment; it only serves files.
	if *nasWorker {
		if err := nas.RunWorker(); err != nil {
			fmt.Fprintln(os.Stderr, "NAS worker:", err)
			os.Exit(1)
		}
		return
	}

	localIdentity := *devMode || *desktopMode
	if localIdentity {
		if err := setDevCredentials(); err != nil {
			log.Fatal().Err(err).Msg("Failed to initialize development credentials")
		}
	}

	// The container entrypoint reads this report before server startup creates storage.
	if *printInit {
		report, err := initReport(*configPath, localIdentity)
		if err != nil {
			fmt.Fprintln(os.Stderr, "boxbox: load configuration:", err)
			os.Exit(1)
		}
		fmt.Println(report)
		return
	}

	var token string
	if *desktopMode {
		var err error
		token, err = desktopToken()
		if err != nil {
			log.Fatal().Err(err).Msg("Invalid desktop launch")
		}
	}

	// Configure zerolog
	zerolog.TimeFieldFormat = zerolog.TimeFormatUnix
	log.Logger = log.Output(zerolog.ConsoleWriter{Out: os.Stderr, TimeFormat: time.RFC3339})

	// Under the NAS supervisor, the API uses the configuration the supervisor
	// loaded as root: the API's identity may not be able to read the file.
	var loadResult *config.LoadResult
	var err error
	if *nasAPI {
		handoff := nas.SupervisorConfig()
		loadResult, err = config.Decode(handoff)
		_ = handoff.Close()
	} else {
		loadResult, err = config.LoadWithReport(*configPath, localIdentity)
	}
	if err != nil {
		log.Fatal().Err(err).Msg("Failed to load configuration")
	}
	cfg := loadResult.Config
	if *devMode {
		cfg.Host = "127.0.0.1"
		log.Warn().Msg("DEVELOPMENT MODE: authentication disabled; listening on loopback only")
	}
	if *desktopMode {
		cfg.Host = "127.0.0.1"
		cfg.Port = 0
		cfg.AllowedOrigins = nil
		cfg.TrustedProxies = nil
	}

	if localIdentity {
		log.Info().Msg("OIDC sign-in is disabled in development and desktop mode")
	}

	var workers *nas.Workers
	switch {
	case cfg.NAS.Enabled() && (*devMode || *desktopMode):
		log.Fatal().Msg("NAS identities cannot be used with --dev or --desktop")
	case cfg.NAS.Enabled() && !*nasAPI:
		var handoff bytes.Buffer
		if err := loadResult.Encode(&handoff); err != nil {
			log.Fatal().Err(err).Msg("Failed to prepare configuration for the API")
		}
		os.Exit(nas.RunSupervisor(cfg.NAS, os.Args[1:], config.ShutdownTimeout+5*time.Second, handoff.Bytes()))
	case cfg.NAS.Enabled():
		workers, err = nas.ConnectToSupervisor(cfg.NAS)
		if err != nil {
			log.Fatal().Err(err).Msg("Failed to start NAS mode")
		}
		log.Info().Strs("accounts", workers.Accounts()).Msg("NAS mode: file access runs as each account's identity")
	case *nasAPI:
		log.Fatal().Msg("--nas-api needs NAS identities in the configuration")
	}

	for _, warning := range loadResult.Warnings {
		log.Warn().
			Str("legacy", warning.Legacy).
			Str("replacement", warning.Replacement).
			Msg(warning.Message)
	}
	if loadResult.SavedAdmin != "" {
		log.Info().Str("user", loadResult.SavedAdmin).Msg("Using the admin account saved by first-run setup")
	}

	log.Info().
		Int("port", cfg.Port).
		Str("host", cfg.Host).
		Int("mount_points", len(cfg.MountPoints)).
		Msg("Configuration loaded")

	// Create context that listens for shutdown signals
	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	// Initialize components
	app, err := initializeServerWithResult(loadResult, localIdentity, *desktopMode, workers)
	if err != nil {
		log.Fatal().Err(err).Msg("Failed to initialize server")
	}
	server := app.server
	app.start(ctx)
	log.Info().Msg("WebSocket hub, jobs, and auth and upload cleanup started")

	// Ensure data directory exists for settings storage
	if err := os.MkdirAll(cfg.DataDir, 0755); err != nil {
		log.Warn().Err(err).Str("path", cfg.DataDir).Msg("Could not create data directory, settings may not persist")
	} else {
		log.Info().Str("path", cfg.DataDir).Msg("Data directory created/verified")
	}

	// Cancel long-lived event streams before waiting for HTTP shutdown.
	server.BaseContext = func(net.Listener) context.Context { return ctx }
	// Bind before announcing readiness so the desktop app never guesses a port.
	listener, err := net.Listen("tcp", server.Addr)
	if err != nil {
		log.Fatal().Err(err).Msg("Failed to listen")
	}
	// Deleting files starts only once this process owns the port, so a second
	// launch against the same data directory cannot run a pass first.
	app.shares.StartExpiryCleanup(ctx)
	log.Info().Msg("Share expiry cleanup started")
	// Accounts change only with the configuration, so removed ones show at start.
	// The local identity of dev and desktop mode is not an account.
	if !localIdentity && (!cfg.NeedsSetup() || app.auth.HasAccounts()) {
		if err := app.recent.Prune(func(username string) bool {
			return !configuredName(cfg, username) && (app.people == nil || !app.people.AccountExists(username))
		}); err != nil {
			log.Warn().Err(err).Msg("Could not remove recent files of removed accounts")
		}
	}
	if *desktopMode {
		chooser, closeChooser := startDesktopChooser(ctx, cfg)
		defer closeChooser()
		server.Handler = desktopHandler(desktopRoutesWithChooser(server.Handler, cfg, chooser), listener.Addr().String(), token)
	}
	// Start HTTP server in background
	go func() {
		addr := fmt.Sprintf("%s:%d", cfg.Host, cfg.Port)
		log.Info().Str("addr", addr).Msg("Starting HTTP server")
		if err := server.Serve(listener); err != nil && err != http.ErrServerClosed {
			log.Fatal().Err(err).Msg("HTTP server error")
		}
	}()
	if *desktopMode {
		if err := json.NewEncoder(os.Stdout).Encode(map[string]string{"url": "http://" + listener.Addr().String()}); err != nil {
			log.Fatal().Err(err).Msg("Failed to announce desktop server")
		}
	}

	// Wait for shutdown signal
	waitForShutdown(cancel, app, *desktopMode, workers != nil)
}

// initMode tells the container entrypoint whether it may drop to the runtime
// user. NAS mode needs root so the supervisor can start workers under their
// own identities.
func initMode(cfg *model.ServerConfig) string {
	if cfg.NAS.Enabled() {
		return "root"
	}
	return "drop"
}

// initReport returns the two lines the container entrypoint reads: the init
// mode and the configured data directory. The entrypoint repairs ownership of
// that directory and /tmp/boxbox before dropping to PUID/PGID, so a custom
// data_dir must not be mistaken for the default /data.
func initReport(configPath string, localIdentity bool) (string, error) {
	result, err := config.LoadWithReport(configPath, localIdentity)
	if err != nil {
		return "", err
	}
	return initMode(result.Config) + "\n" + result.Config.DataDir, nil
}

// app is the assembled server and the background work it owns.
type app struct {
	server  *http.Server
	hub     *websocket.Hub
	auth    service.AuthService
	shares  service.ShareService
	recent  *service.RecentStore
	mounts  *service.MountRegistry
	people  *service.PeopleService
	trash   *service.TrashService
	catalog *service.CatalogService
	stacks  fileStacks
}

func (a *app) start(ctx context.Context) {
	go a.hub.Run(ctx)
	for _, stack := range a.stacks.all() {
		stack.start(ctx)
	}
	if err := a.catalog.Start(ctx); err != nil {
		log.Error().Err(err).Msg("Could not start the catalog; search falls back to names")
	}
	a.auth.StartCleanup(ctx)
	if a.trash != nil {
		a.trash.StartCleanup(ctx)
	}
}

// stopJobs stops the job workers, which must end before the HTTP server.
func (a *app) stopJobs() {
	for _, stack := range a.stacks.all() {
		stack.jobs.Stop()
	}
}

func (a *app) stopCleanups() {
	a.auth.StopCleanup()
	if a.trash != nil {
		a.trash.StopCleanup()
	}
	for _, stack := range a.stacks.all() {
		stack.streams.StopCleanup()
	}
	a.catalog.Stop()
}

// initializeServer creates and configures all server components. With
// workers, each mapped account reaches user files only through its worker.
func initializeServer(cfg *model.ServerConfig, devMode, desktopMode bool, workers *nas.Workers) (*app, error) {
	return initializeServerWithResult(&config.LoadResult{Config: cfg}, devMode, desktopMode, workers)
}

func initializeServerWithResult(loadResult *config.LoadResult, devMode, desktopMode bool, workers *nas.Workers) (*app, error) {
	cfg := loadResult.Config
	// Create filesystem abstraction (using real OS filesystem)
	fs := filesystem.NewOsFS()

	// Ensure mount point directories exist
	for _, mp := range cfg.MountPoints {
		exists, err := fs.Exists(mp.Path)
		if err != nil {
			log.Warn().Err(err).Str("path", mp.Path).Str("name", mp.Name).Msg("Error checking mount point")
			continue
		}
		if !exists {
			log.Warn().Str("path", mp.Path).Str("name", mp.Name).Msg("Mount point directory does not exist")
		} else {
			log.Info().Str("path", mp.Path).Str("name", mp.Name).Bool("read_only", mp.ReadOnly).Msg("Mount point configured")
		}
	}

	// Create WebSocket hub
	hub := websocket.NewHub()

	mountRegistry, err := service.NewMountRegistry(fs, service.MountRegistryConfig{
		DataDir:           cfg.DataDir,
		ConfigFile:        loadResult.ConfigFile,
		AllowRootMount:    cfg.AllowRootMount,
		NASEnabled:        cfg.NAS.Enabled(),
		DeclarativeMounts: cfg.MountPoints,
		MountSources:      loadResult.MountSources,
		BaseConflicts:     loadResult.Conflicts,
		Hub:               hub,
	})
	if err != nil {
		return nil, fmt.Errorf("initialize mount registry: %w", err)
	}

	// Create services
	authService, err := service.NewAuthService(fs, service.AuthServiceConfig{
		DataDir:               cfg.DataDir,
		JWTSecret:             cfg.JWTSecret,
		Users:                 cfg.Users,
		SSOUsers:              cfg.OIDC.Users,
		PasswordLoginDisabled: cfg.OIDC.DisablePasswordLogin,
	})
	if err != nil {
		return nil, fmt.Errorf("initialize auth service: %w", err)
	}
	var oidcHandler *handler.OIDCHandler
	if cfg.OIDC.Enabled() {
		oidcService := service.NewOIDCService(service.OIDCServiceConfig{
			IssuerURL:     cfg.OIDC.IssuerURL,
			ClientID:      cfg.OIDC.ClientID,
			ClientSecret:  cfg.OIDC.ClientSecret,
			RedirectURL:   cfg.OIDC.RedirectURL,
			UsernameClaim: cfg.OIDC.UsernameClaim,
			Scopes:        cfg.OIDC.Scopes,
			JWTSecret:     cfg.JWTSecret,
		})
		go oidcService.Warm()
		oidcHandler = handler.NewOIDCHandler(oidcService, authService, cfg.OIDC.RedirectURL)
		log.Info().Str("issuer", cfg.OIDC.IssuerURL).Int("sso_only_users", len(cfg.OIDC.Users)).
			Bool("password_login", !cfg.OIDC.DisablePasswordLogin).Msg("OIDC sign-in enabled")
	}
	var connectService *service.ConnectService
	if !devMode {
		connectService, err = service.NewConnectService(fs, authService, service.ConnectServiceConfig{DataDir: cfg.DataDir, Users: cfg.Users})
		if err != nil {
			return nil, err
		}
	}

	// The lists live in the data directory, which only the server's own identity writes.
	recent := service.NewRecentStore(fs, cfg.DataDir)

	peopleService, err := service.NewPeopleService(fs, service.PeopleServiceConfig{
		DataDir:          cfg.DataDir,
		ServerName:       cfg.ServerName,
		ConfigFile:       loadResult.ConfigFile,
		DeclarativeUsers: cfg.Users,
		SSOUsers:         cfg.OIDC.Users,
		DeclarativeSrc:   loadResult.UserSources,
		DeclarativeOwner: cfg.Owners,
		OwnerSource:      loadResult.OwnerSource,
		NASIdentities:    cfg.NAS.Identities,
		BaseConflicts:    loadResult.Conflicts,
		Auth:             authService,
		Connect:          connectService,
		Mounts:           mountRegistry,
		Recent:           recent,
		Hub:              hub,
		DevMode:          devMode,
	})
	if err != nil {
		return nil, fmt.Errorf("initialize people service: %w", err)
	}

	trashService, err := service.NewTrashService(fs, cfg.DataDir, mountRegistry, peopleService)
	if err != nil {
		return nil, fmt.Errorf("initialize trash service: %w", err)
	}

	var setup *service.Setup
	if cfg.NeedsSetup() && !authService.HasAccounts() && !devMode {
		token, generated, err := service.SetupTokenFromEnvironment()
		if err != nil {
			return nil, err
		}
		onAccount := func(username, avatar string) {
			if connectService != nil {
				connectService.NoteAccount(username)
			}
			peopleService.NoteSetupOwner(username, avatar)
		}
		setup = service.NewSetup(fs, cfg.DataDir, authService, token, onAccount)
		logSetup(token, generated)
	}

	thumbnailLimit, err := service.NewThumbnailLimitWithDisk(filepath.Join(cfg.DataDir, "thumbnails"), service.DefaultThumbnailDiskBytes)
	if err != nil {
		log.Warn().Err(err).Msg("Thumbnails are kept in memory only")
		thumbnailLimit = service.NewThumbnailLimit()
	}
	userFS := func(string) (filesystem.FS, error) { return fs, nil }
	if workers != nil {
		userFS = func(account string) (filesystem.FS, error) {
			if accountFS, ok := workers.FS(account); ok {
				return accountFS, nil
			}
			return nil, service.ErrNoFileAccess
		}
	}
	catalogService, err := service.NewCatalogService(service.CatalogConfig{
		DataDir:      cfg.DataDir,
		Mounts:       mountRegistry.EffectiveMounts,
		Authorizer:   peopleService,
		RequireOwner: peopleService.RequireOwner,
		Files:        userFS,
		Notify:       hub,
		PollEvery:    time.Duration(cfg.Catalog.PollMinutes) * time.Minute,
		Processing:   cfg.Processing,
		Thumbnails:   thumbnailLimit,
	})
	if err != nil {
		return nil, fmt.Errorf("initialize catalog: %w", err)
	}
	trashService.SetChanges(catalogService)

	var stacks fileStacks
	// Shares read as any account, so every stack records its jobs' archives in one set.
	archiveTemps := service.NewArchiveTemps()
	var userFiles func(account string) (filesystem.FS, error)
	if workers == nil {
		stacks.shared, err = newFileStack(fs, nil, archiveTemps, mountRegistry.EffectiveMounts, peopleService, hub, cfg, desktopMode, thumbnailLimit, recent, catalogService)
		if err != nil {
			return nil, err
		}
	} else {
		stacks.byAccount = make(map[string]*fileStack)
		for _, account := range workers.Accounts() {
			accountFS, _ := workers.FS(account)
			// The supervisor starts the worker with exactly these ids.
			ids := cfg.NAS.Identities[account]
			identity := service.Identity{UID: ids.UID, GID: ids.GID, Groups: ids.Groups}
			stacks.byAccount[account], err = newFileStack(accountFS, &identity, archiveTemps, mountRegistry.EffectiveMounts, peopleService, hub, cfg, desktopMode, thumbnailLimit, recent, catalogService)
			if err != nil {
				return nil, err
			}
		}
		userFiles = func(account string) (filesystem.FS, error) {
			if accountFS, ok := workers.FS(account); ok {
				return accountFS, nil
			}
			return nil, service.ErrNoFileAccess
		}
		trashService.SetUserFiles(userFiles)
		trashService.SetNASAccounts(workers.Accounts)
	}

	systemService := service.NewSystemService()

	settingsService := service.NewSettingsService(fs, service.SettingsServiceConfig{
		DataDir: cfg.DataDir,
	})

	shareService := service.NewShareService(fs, service.ShareServiceConfig{
		DataDir:        cfg.DataDir,
		MaxUploadBytes: int64(cfg.MaxUploadMB) * 1024 * 1024,
		Mounts:         mountRegistry.ShareMounts,
		Files:          userFiles,
		ArchiveTemps:   archiveTemps,
		Authorizer:     peopleService,
		Changes:        catalogService,
	})

	// Create handlers
	authHandler := handler.NewAuthHandler(authService, cfg.OIDC.RedirectURL)
	authHandler.SetSetup(setup)
	wsHandler := handler.NewWebSocketHandler(hub, authService, cfg.AllowedOrigins)
	wsHandler.SetDevMode(devMode)
	systemHandler := handler.NewSystemHandler(systemService, cfg.ChunkSizeMB)
	settingsHandler := handler.NewSettingsHandler(settingsService)
	shareHandler := handler.NewShareHandler(shareService, settingsService, cfg.MaxUploadMB)
	peopleHandler := handler.NewPeopleHandler(peopleService, authService, connectService, hub, cfg.OIDC.RedirectURL, devMode)
	storageHandler := handler.NewStorageHandler(mountRegistry, peopleService, trashService)
	trashHandler := handler.NewTrashHandler(trashService)
	catalogHandler := handler.NewCatalogHandler(catalogService)

	// Create router
	router := createRouter(cfg, devMode, authService, authHandler, stacks, wsHandler, systemHandler, settingsHandler, shareHandler, shareService, desktopMode, connectService, oidcHandler, setup, peopleHandler, storageHandler, trashHandler, catalogHandler)

	// Create HTTP server
	server := &http.Server{
		Addr:         fmt.Sprintf("%s:%d", cfg.Host, cfg.Port),
		Handler:      router,
		ReadTimeout:  config.HTTPReadTimeout,
		WriteTimeout: config.HTTPWriteTimeout,
		IdleTimeout:  config.HTTPIdleTimeout,
	}

	return &app{
		server:  server,
		hub:     hub,
		auth:    authService,
		shares:  shareService,
		recent:  recent,
		mounts:  mountRegistry,
		people:  peopleService,
		trash:   trashService,
		catalog: catalogService,
		stacks:  stacks,
	}, nil
}

// configuredName reports whether the configuration names the account, as a
// password user or an SSO-only user. Like the auth service's account set, it
// does not depend on whether OIDC is enabled.
func configuredName(cfg *model.ServerConfig, username string) bool {
	_, ok := cfg.Users[username]
	return ok || slices.Contains(cfg.OIDC.Users, username)
}

func authConfigResponse(cfg *model.ServerConfig, setup *service.Setup) handler.AuthConfigResponse {
	if setup != nil && setup.Required() {
		return handler.AuthConfigResponse{Setup: &handler.AuthConfigSetup{TokenRequired: setup.TokenRequired()}}
	}
	response := handler.AuthConfigResponse{PasswordLogin: !cfg.OIDC.DisablePasswordLogin}
	if cfg.OIDC.Enabled() {
		response.OIDC = &handler.AuthConfigOIDC{Name: cfg.OIDC.ProviderName}
	}
	return response
}

func logSetup(token string, generated bool) {
	if generated {
		log.Warn().Str("setup_token", token).Msg("First-run setup is waiting. Enter this token on the setup page to choose the admin password.")
		return
	}
	log.Warn().Msg("First-run setup is waiting. Enter BOXBOX_SETUP_TOKEN on the setup page to choose the admin password.")
}

// shareRateLimitRPS bounds the public share-link endpoints. It is higher than
// the auth default because a single recipient page load fires info, preview,
// and media range requests in quick succession, which a 2 rps budget would
// reject with 429s.
const shareRateLimitRPS = 5.0

// createRouter sets up chi router with all routes and middleware
func createRouter(
	cfg *model.ServerConfig,
	devMode bool,
	authService service.AuthService,
	authHandler *handler.AuthHandler,
	stacks fileStacks,
	wsHandler *handler.WebSocketHandler,
	systemHandler *handler.SystemHandler,
	settingsHandler *handler.SettingsHandler,
	shareHandler *handler.ShareHandler,
	shareService service.ShareService,
	desktopMode bool,
	connectService *service.ConnectService,
	oidcHandler *handler.OIDCHandler,
	setup *service.Setup,
	peopleHandler *handler.PeopleHandler,
	storageHandler *handler.StorageHandler,
	trashHandler *handler.TrashHandler,
	catalogHandler *handler.CatalogHandler,
) chi.Router {
	r := chi.NewRouter()

	staticHandler, staticErr := static.NewHandler(devMode, desktopMode)
	// Crawlers cannot pass the desktop host and cookie gate, so desktop mode has no previews.
	var sharePreview *handler.SharePreviewHandler
	if staticErr == nil && !desktopMode {
		sharePreview = handler.NewSharePreviewHandler(shareService, staticHandler, cfg.PublicURL)
	}

	// Global middleware
	r.Use(chimiddleware.RequestID)
	r.Use(middleware.RequestLogger)
	r.Use(chimiddleware.Recoverer)
	r.Use(middleware.SecurityHeaders)
	if setup != nil {
		r.Use(middleware.SetupGate(setup.Required))
	}

	// Health check endpoint (no auth required)
	r.Get("/health", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		w.WriteHeader(http.StatusOK)
		w.Write([]byte(`{"status":"ok"}`))
	})

	// API routes
	r.Route("/api/v1", func(r chi.Router) {
		// Health check also available under API path
		r.Get("/health", func(w http.ResponseWriter, r *http.Request) {
			w.Header().Set("Content-Type", "application/json")
			w.WriteHeader(http.StatusOK)
			w.Write([]byte(`{"status":"ok"}`))
		})
		// Auth routes: public login/refresh/setup plus protected identity and sessions
		r.Route("/auth", func(r chi.Router) {
			r.Group(func(r chi.Router) {
				r.Use(middleware.RejectClientCredentials)
				// Constant and public: loading the login page must not spend the sign-in budget.
				r.Get("/config", handler.AuthConfig(func() handler.AuthConfigResponse {
					return authConfigResponse(cfg, setup)
				}))
				r.Group(func(r chi.Router) {
					r.Use(middleware.RateLimit(cfg.RateLimitRPS, cfg.TrustedProxies...))
					authHandler.RegisterRoutes(r)
					if oidcHandler != nil {
						oidcHandler.RegisterRoutes(r)
					}
				})
			})
			if peopleHandler != nil {
				r.Group(func(r chi.Router) {
					if devMode {
						r.Use(middleware.RejectClientCredentials)
						r.Use(middleware.DevelopmentAuth)
					} else {
						r.Use(middleware.JWTAuth(authService, connectService))
					}
					peopleHandler.RegisterSessionRoutes(r)
				})
			}
		})
		if connectService != nil {
			connectHandler := handler.NewConnectHandler(connectService)
			r.Route("/connect", func(r chi.Router) {
				connectHandler.RegisterPublicRoutes(r, middleware.RateLimit(0.5, cfg.TrustedProxies...))
				r.Group(func(r chi.Router) {
					r.Use(middleware.JWTAuth(authService, connectService))
					r.Use(middleware.RateLimit(cfg.RateLimitRPS, cfg.TrustedProxies...))
					connectHandler.RegisterRoutes(r)
				})
			})
		}

		// Public single-use invitation preview and redemption
		if peopleHandler != nil {
			r.Route("/invites", func(r chi.Router) {
				r.Use(middleware.RejectClientCredentials)
				r.Use(middleware.RateLimit(cfg.RateLimitRPS, cfg.TrustedProxies...))
				peopleHandler.RegisterPublicInviteRoutes(r)
			})
		}

		// Public share-link routes (the share token is the only credential)
		r.Route("/share", func(r chi.Router) {
			r.Use(middleware.RateLimit(shareRateLimitRPS, cfg.TrustedProxies...))
			shareHandler.RegisterPublicRoutes(r)
			if sharePreview != nil {
				r.Get("/{token}/thumbnail", sharePreview.Image)
			}
		})

		// Protected routes (auth required)
		r.Group(func(r chi.Router) {
			if devMode {
				r.Use(middleware.RejectClientCredentials)
				r.Use(middleware.DevelopmentAuth)
			} else {
				r.Use(middleware.JWTAuth(authService, connectService))
			}

			// User-file routes use the signed-in account's file stack.
			r.Mount("/files", stacks.route(func(s *fileStack) http.Handler { return s.files }))
			r.Mount("/empty-directories", stacks.route(func(s *fileStack) http.Handler { return s.emptyDirectories }))
			r.Mount("/stream", stacks.route(func(s *fileStack) http.Handler { return s.stream }))
			r.Mount("/search", stacks.route(func(s *fileStack) http.Handler { return s.search }))
			r.Mount("/jobs", stacks.route(func(s *fileStack) http.Handler { return s.job }))
			r.Mount("/recent", stacks.route(func(s *fileStack) http.Handler { return s.recent }))
			r.Mount("/library", stacks.route(func(s *fileStack) http.Handler { return s.library }))
			r.Mount("/smart-folders", stacks.route(func(s *fileStack) http.Handler { return s.smartFolders }))
			r.Mount("/collections", stacks.route(func(s *fileStack) http.Handler { return s.collections }))
			r.Mount("/rename", stacks.route(func(s *fileStack) http.Handler { return s.rename }))
			r.Mount("/content-types", stacks.route(func(s *fileStack) http.Handler { return s.contentTypes }))

			// Indexing and processing settings, for owners
			r.Route("/catalog", catalogHandler.RegisterRoutes)
			r.Route("/processing", catalogHandler.RegisterProcessingRoutes)

			// System operations
			r.Route("/system", func(r chi.Router) {
				systemHandler.RegisterRoutes(r)
			})

			// Settings operations
			r.Route("/settings", func(r chi.Router) {
				settingsHandler.RegisterRoutes(r)
			})

			// Share link management and direct people sharing
			r.Route("/shares", func(r chi.Router) {
				shareHandler.RegisterRoutes(r)
				if peopleHandler != nil {
					peopleHandler.RegisterDirectShareRoutes(r)
				}
			})

			// People, grants, and invitations
			if peopleHandler != nil {
				r.Route("/people", func(r chi.Router) {
					peopleHandler.RegisterRoutes(r)
				})
			}

			// Owner server storage, rescan, diagnostics, and Trash policies
			if storageHandler != nil {
				r.Route("/storage", func(r chi.Router) {
					storageHandler.RegisterRoutes(r)
				})
			}

			// Bounded per-server Trash
			if trashHandler != nil {
				r.Route("/trash", func(r chi.Router) {
					trashHandler.RegisterRoutes(r)
				})
			}
		})

		// WebSocket endpoint (auth handled in handler)
		r.With(middleware.RejectClientCredentials).Get("/ws", wsHandler.ServeWS)
	})

	// Static file handler for SPA frontend (catch-all)
	// This must be after all API routes
	if staticErr != nil {
		log.Warn().Err(staticErr).Msg("Static handler not available, frontend will not be served")
	} else {
		if sharePreview != nil {
			// A separate budget from the share API; over it, crawlers still get generic tags.
			page := middleware.RateLimitOr(shareRateLimitRPS, http.HandlerFunc(sharePreview.GenericPage),
				cfg.TrustedProxies...)(http.HandlerFunc(sharePreview.Page))
			r.Method(http.MethodGet, "/s/{token}", page)
			r.Method(http.MethodHead, "/s/{token}", page)
		}
		r.NotFound(staticHandler.ServeHTTP)
		log.Info().Msg("Static file handler initialized for SPA frontend")
	}

	return r
}

// waitForShutdown handles graceful shutdown on interrupt signals
func waitForShutdown(cancel context.CancelFunc, app *app, desktopMode, nasMode bool) {
	// Create channel to receive OS signals
	sigCh := make(chan os.Signal, 1)
	signal.Notify(sigCh, os.Interrupt, syscall.SIGTERM)
	if nasMode {
		// After Notify, so a stop requested during startup is still graceful.
		nas.WatchShutdown(sigCh)
	}
	if desktopMode {
		// The desktop parent keeps stdin open; EOF also handles a crashed parent.
		go func() {
			_, _ = io.Copy(io.Discard, os.Stdin)
			sigCh <- syscall.SIGTERM
		}()
	}

	// Wait for signal
	sig := <-sigCh
	log.Info().Str("signal", sig.String()).Msg("Received shutdown signal")

	// Cancel context to stop background goroutines
	cancel()

	// Create shutdown context with timeout
	shutdownCtx, shutdownCancel := context.WithTimeout(context.Background(), config.ShutdownTimeout)
	defer shutdownCancel()

	// Stop job service
	log.Info().Msg("Stopping job service...")
	app.stopJobs()

	// Shutdown HTTP server
	log.Info().Msg("Shutting down HTTP server...")
	if err := app.server.Shutdown(shutdownCtx); err != nil {
		log.Error().Err(err).Msg("Error during server shutdown")
	}

	log.Info().Msg("Server shutdown complete")

	// Stop background cleanups
	app.stopCleanups()
	if err := app.shares.StopExpiryCleanup(shutdownCtx); err != nil {
		log.Warn().Err(err).Msg("Stopped waiting for expired share cleanup")
	}
}
