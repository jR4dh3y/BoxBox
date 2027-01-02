package model

import (
	"strings"
	"testing"
)

const validTestBcryptHash = "$2a$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy"

func TestServerConfigRejectsUnsafeAuthDefaults(t *testing.T) {
	validMounts := []MountPoint{{Name: "home", Path: "/home/user"}}

	tests := []struct {
		name string
		cfg  ServerConfig
	}{
		{
			name: "placeholder jwt secret",
			cfg: ServerConfig{
				JWTSecret:   "change-me-in-production",
				Users:       map[string]string{"admin": "correct-password"},
				MountPoints: validMounts,
				Port:        80,
				MaxUploadMB: 1,
				ChunkSizeMB: 1,
			},
		},
		{
			name: "placeholder password",
			cfg: ServerConfig{
				JWTSecret:   "test-secret",
				Users:       map[string]string{"admin": "change-me-in-production"},
				MountPoints: validMounts,
				Port:        80,
				MaxUploadMB: 1,
				ChunkSizeMB: 1,
			},
		},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			if err := tt.cfg.Validate(); err == nil {
				t.Fatal("expected validation error")
			}
		})
	}
}

func TestServerConfigAllowsMissingUsersForSetup(t *testing.T) {
	cfg := ServerConfig{
		JWTSecret:   "0123456789abcdef0123456789abcdef",
		MountPoints: []MountPoint{{Name: "home", Path: "/tmp"}},
		Port:        8080,
		MaxUploadMB: 1,
		ChunkSizeMB: 1,
	}
	if err := cfg.Validate(); err != nil {
		t.Fatalf("missing users: %v", err)
	}
	if !cfg.NeedsSetup() {
		t.Fatal("expected setup when no accounts are configured")
	}
	cfg.Users = map[string]string{"admin": validTestBcryptHash}
	if cfg.NeedsSetup() {
		t.Fatal("a configured hash should skip setup")
	}
}

func TestServerConfigRequiresStrongHashedCredentials(t *testing.T) {
	base := ServerConfig{
		JWTSecret:   "0123456789abcdef0123456789abcdef",
		Users:       map[string]string{"admin": validTestBcryptHash},
		MountPoints: []MountPoint{{Name: "home", Path: "/tmp"}},
		Port:        80,
		MaxUploadMB: 1,
		ChunkSizeMB: 1,
	}
	if err := base.Validate(); err != nil {
		t.Fatalf("valid security config rejected: %v", err)
	}

	plaintext := base
	plaintext.Users = map[string]string{"admin": "correct-password"}
	if err := plaintext.Validate(); err == nil {
		t.Fatal("plaintext password was accepted")
	}

	shortSecret := base
	shortSecret.JWTSecret = "too-short"
	if err := shortSecret.Validate(); err == nil {
		t.Fatal("short JWT secret was accepted")
	}
}

func TestServerConfigRejectsFilesystemRootMountByDefault(t *testing.T) {
	cfg := ServerConfig{
		JWTSecret:   "0123456789abcdef0123456789abcdef",
		Users:       map[string]string{"admin": validTestBcryptHash},
		MountPoints: []MountPoint{{Name: "root", Path: "/"}},
		Port:        80,
		MaxUploadMB: 1,
		ChunkSizeMB: 1,
	}
	if err := cfg.Validate(); err == nil {
		t.Fatal("root filesystem mount was accepted without override")
	}
	cfg.AllowRootMount = true
	if err := cfg.Validate(); err != nil {
		t.Fatalf("explicit root mount override rejected: %v", err)
	}
}

func TestClassifyMountPoints(t *testing.T) {
	kinds := func(mounts []MountPoint) map[string]string {
		result := make(map[string]string, len(mounts))
		for _, mount := range ClassifyMountPoints(mounts) {
			result[mount.Name] = mount.Kind
		}
		return result
	}

	docker := kinds([]MountPoint{
		{Name: "drives", Path: "/media/devmon", AutoDiscover: true},
		{Name: "home", Path: "/home/user"},
		{Name: "downloads", Path: "/home/user/Downloads"},
		{Name: "pictures", Path: "/home/user/Pictures/"},
	})
	want := map[string]string{"drives": MountKindDrive, "home": MountKindDrive, "downloads": MountKindPlace, "pictures": MountKindPlace}
	for name, kind := range want {
		if docker[name] != kind {
			t.Errorf("docker defaults: %s kind = %q, want %q", name, docker[name], kind)
		}
	}

	// Everything is inside "/", so a root mount must not turn every mount into a place.
	withRoot := kinds([]MountPoint{
		{Name: "root", Path: "/"},
		{Name: "home", Path: "/home/user"},
		{Name: "downloads", Path: "/home/user/Downloads"},
		{Name: "homey", Path: "/home/username"},
	})
	if withRoot["root"] != MountKindDrive || withRoot["home"] != MountKindDrive || withRoot["downloads"] != MountKindPlace || withRoot["homey"] != MountKindDrive {
		t.Errorf("root mount classification = %v", withRoot)
	}

	explicit := kinds([]MountPoint{
		{Name: "home", Path: "/home/user", Kind: MountKindPlace},
		{Name: "downloads", Path: "/home/user/Downloads", Kind: MountKindDrive},
	})
	if explicit["home"] != MountKindPlace || explicit["downloads"] != MountKindDrive {
		t.Errorf("explicit kinds were overridden: %v", explicit)
	}
}

func TestValidateRejectsUnknownMountKind(t *testing.T) {
	cfg := ServerConfig{
		JWTSecret:   "0123456789abcdef0123456789abcdef",
		Users:       map[string]string{"admin": validTestBcryptHash},
		MountPoints: []MountPoint{{Name: "data", Path: "/data", Kind: "shortcut"}},
		Port:        80,
		MaxUploadMB: 1,
		ChunkSizeMB: 1,
	}
	if err := cfg.Validate(); err == nil || !strings.Contains(err.Error(), "kind") {
		t.Fatalf("Validate() = %v, want a kind error", err)
	}
}

func TestValidateOIDC(t *testing.T) {
	enabled := OIDCConfig{
		IssuerURL:     "https://auth.example.com",
		ClientID:      "boxbox",
		RedirectURL:   "https://files.example.com/api/v1/auth/oidc/callback",
		ProviderName:  "SSO",
		UsernameClaim: "preferred_username",
		Scopes:        []string{"openid", "profile"},
	}
	tests := []struct {
		name    string
		users   map[string]string
		edit    func(*OIDCConfig)
		wantErr string
	}{
		{name: "off"},
		{name: "on", edit: func(c *OIDCConfig) { *c = enabled }},
		{name: "unusable password account with password login disabled", users: map[string]string{strings.Repeat("a", 65): validTestBcryptHash}, edit: func(c *OIDCConfig) {
			*c = enabled
			c.DisablePasswordLogin = true
		}, wantErr: "at least one usable OIDC account"},
		{name: "long password account remains usable with password login", users: map[string]string{strings.Repeat("a", 65): validTestBcryptHash}, edit: func(c *OIDCConfig) { *c = enabled }},
		{name: "valid sso account alongside unusable password account", users: map[string]string{strings.Repeat("a", 65): validTestBcryptHash}, edit: func(c *OIDCConfig) {
			*c = enabled
			c.DisablePasswordLogin = true
			c.Users = []string{"carol"}
		}},
		{name: "sso-only accounts without password users", users: map[string]string{}, edit: func(c *OIDCConfig) {
			*c = enabled
			c.Users = []string{"carol"}
		}},
		{name: "oidc with no accounts yet waits for setup", users: map[string]string{}, edit: func(c *OIDCConfig) { *c = enabled }},
		{name: "settings without issuer", edit: func(c *OIDCConfig) { c.ClientID = "boxbox" }, wantErr: "issuer_url is required"},
		{name: "relative issuer", edit: func(c *OIDCConfig) { *c = enabled; c.IssuerURL = "auth.example.com" }, wantErr: "issuer_url must be"},
		{name: "missing client", edit: func(c *OIDCConfig) { *c = enabled; c.ClientID = "" }, wantErr: "client_id is required"},
		{name: "missing redirect", edit: func(c *OIDCConfig) { *c = enabled; c.RedirectURL = "" }, wantErr: "redirect_url is required"},
		{name: "prefixed redirect", edit: func(c *OIDCConfig) {
			*c = enabled
			c.RedirectURL = "https://files.example.com/boxbox/api/v1/auth/oidc/callback"
		}, wantErr: "redirect_url must be"},
		{name: "no openid scope", edit: func(c *OIDCConfig) { *c = enabled; c.Scopes = []string{"profile"} }, wantErr: "openid"},
		{name: "blank claim", edit: func(c *OIDCConfig) { *c = enabled; c.UsernameClaim = " " }, wantErr: "username_claim"},
		{name: "bad sso user", edit: func(c *OIDCConfig) { *c = enabled; c.Users = []string{" carol"} }, wantErr: "oidc.users[0]"},
	}
	for _, test := range tests {
		t.Run(test.name, func(t *testing.T) {
			cfg := ServerConfig{
				JWTSecret:   "0123456789abcdef0123456789abcdef",
				Users:       map[string]string{"admin": validTestBcryptHash},
				MountPoints: []MountPoint{{Name: "data", Path: "/data"}},
				Port:        80,
				MaxUploadMB: 1,
				ChunkSizeMB: 1,
			}
			if test.users != nil {
				cfg.Users = test.users
			}
			if test.edit != nil {
				test.edit(&cfg.OIDC)
			}
			err := cfg.Validate()
			if test.wantErr == "" {
				if err != nil {
					t.Fatalf("Validate() = %v", err)
				}
				return
			}
			if err == nil || !strings.Contains(err.Error(), test.wantErr) {
				t.Fatalf("Validate() = %v, want %q", err, test.wantErr)
			}
		})
	}
}

func TestNASIdentityBeforeAccountCreation(t *testing.T) {
	nas := NASConfig{
		ServiceUID: 10001,
		ServiceGID: 10001,
		Identities: map[string]NASIdentity{"carol": {UID: 3002, GID: 3002}},
	}
	if err := nas.validate(nil); err != nil {
		t.Fatal(err)
	}
	nas.Identities[" carol"] = nas.Identities["carol"]
	if err := nas.validate(nil); err == nil {
		t.Fatal("accepted a mapping that cannot be invited")
	}
}

func TestValidatePublicURL(t *testing.T) {
	base := ServerConfig{
		JWTSecret:   "0123456789abcdef0123456789abcdef",
		Users:       map[string]string{"admin": validTestBcryptHash},
		MountPoints: []MountPoint{{Name: "data", Path: "/data"}},
		Port:        80,
		MaxUploadMB: 1,
		ChunkSizeMB: 1,
	}
	for value, ok := range map[string]bool{
		"":                                true,
		"https://files.example.com":       true,
		"https://files.example.com/":      true,
		"http://192.168.1.5:8080":         true,
		"https://files.example.com:65535": true,
		"https://files.example.com:65536": false,
		"https://files.example.com:0":     false,
		"ftp://files.example.com":         false,
		"files.example.com":               false,
		"https://files.example.com/box":   false,
		"https://files.example.com/?a=1":  false,
		"https://files.example.com/#x":    false,
		"https://files.example.com?":      false,
		"https://files.example.com#":      false,
		"https://user@files.example.com":  false,
	} {
		cfg := base
		cfg.PublicURL = value
		if err := cfg.Validate(); (err == nil) != ok {
			t.Errorf("Validate(public_url=%q) = %v, want ok=%v", value, err, ok)
		}
	}
}

func TestServerConfigChecksProcessingAndCatalog(t *testing.T) {
	base := ServerConfig{
		JWTSecret:   "0123456789abcdef0123456789abcdef",
		MountPoints: []MountPoint{{Name: "home", Path: "/tmp"}},
		Port:        8080,
		MaxUploadMB: 1,
		ChunkSizeMB: 1,
	}
	for _, provider := range []string{"", "off", "ollama", "openai", "gemini"} {
		cfg := base
		cfg.Processing.Provider = provider
		if err := cfg.Validate(); err != nil {
			t.Errorf("provider %q: %v", provider, err)
		}
	}
	bad := map[string]func(*ServerConfig){
		"unknown provider":   func(c *ServerConfig) { c.Processing.Provider = "llamafile" },
		"negative requests":  func(c *ServerConfig) { c.Processing.MonthlyRequests = -1 },
		"negative tokens":    func(c *ServerConfig) { c.Processing.MonthlyTokens = -1 },
		"negative poll time": func(c *ServerConfig) { c.Catalog.PollMinutes = -5 },
	}
	for name, change := range bad {
		cfg := base
		change(&cfg)
		if err := cfg.Validate(); err == nil {
			t.Errorf("%s was accepted", name)
		}
	}
}
