package config

import (
	"fmt"
	"os"
	"path/filepath"
	"reflect"
	"strconv"
	"strings"
	"testing"
)

const (
	testHashA = "$2a$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy"
	testHashB = "$2b$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWx"
)

func TestLoadUsesBoxBoxEnvironmentPrefix(t *testing.T) {
	clearConfigEnv(t)
	configPath := writeMinimalConfig(t)

	t.Setenv("BOXBOX_JWT_SECRET", "unit-test-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_USERS_admin", testHashA)
	t.Setenv("BOXBOX_ALLOWED_ORIGINS", "https://boxbox.example.com, *.internal.example.com ")
	t.Setenv("BOXBOX_PORT", "9090")

	result, err := LoadWithReport(configPath, false)
	if err != nil {
		t.Fatalf("LoadWithReport() error = %v", err)
	}
	cfg := result.Config

	if cfg.JWTSecret != "unit-test-secret-at-least-thirty-two-bytes" {
		t.Fatalf("JWTSecret = %q, want strong unit-test secret", cfg.JWTSecret)
	}
	if cfg.Users["admin"] != testHashA {
		t.Fatalf("Users[admin] = %q, want test hash", cfg.Users["admin"])
	}
	if cfg.Port != 9090 {
		t.Fatalf("Port = %d, want 9090", cfg.Port)
	}
	wantOrigins := []string{"https://boxbox.example.com", "*.internal.example.com"}
	if !reflect.DeepEqual(cfg.AllowedOrigins, wantOrigins) {
		t.Fatalf("AllowedOrigins = %#v, want %#v", cfg.AllowedOrigins, wantOrigins)
	}
	if len(result.Warnings) != 0 {
		t.Fatalf("Warnings = %#v, want none", result.Warnings)
	}
}

func TestLoadSupportsLegacyFMEnvironmentAliases(t *testing.T) {
	clearConfigEnv(t)
	configPath := writeMinimalConfig(t)

	t.Setenv("FM_JWT_SECRET", "legacy-secret-at-least-thirty-two-bytes")
	t.Setenv("FM_USERS_admin", testHashA)
	t.Setenv("FM_ALLOWED_ORIGINS", "https://legacy.example.com, *.legacy.example.com ")
	t.Setenv("FM_PORT", "9091")
	t.Setenv("FM_HOST", "127.0.0.1")
	t.Setenv("FM_RATE_LIMIT_RPS", "3.5")
	t.Setenv("FM_MAX_UPLOAD_MB", "2048")
	t.Setenv("FM_CHUNK_SIZE_MB", "11")

	result, err := LoadWithReport(configPath, false)
	if err != nil {
		t.Fatalf("LoadWithReport() error = %v", err)
	}
	cfg := result.Config

	if cfg.JWTSecret != "legacy-secret-at-least-thirty-two-bytes" {
		t.Fatalf("JWTSecret = %q, want strong legacy secret", cfg.JWTSecret)
	}
	if cfg.Users["admin"] != testHashA {
		t.Fatalf("Users[admin] = %q, want legacy test hash", cfg.Users["admin"])
	}
	if cfg.Port != 9091 {
		t.Fatalf("Port = %d, want 9091", cfg.Port)
	}
	if cfg.Host != "127.0.0.1" {
		t.Fatalf("Host = %q, want 127.0.0.1", cfg.Host)
	}
	if cfg.RateLimitRPS != 3.5 {
		t.Fatalf("RateLimitRPS = %v, want 3.5", cfg.RateLimitRPS)
	}
	if cfg.MaxUploadMB != 2048 {
		t.Fatalf("MaxUploadMB = %d, want 2048", cfg.MaxUploadMB)
	}
	if cfg.ChunkSizeMB != 11 {
		t.Fatalf("ChunkSizeMB = %d, want 11", cfg.ChunkSizeMB)
	}
	wantOrigins := []string{"https://legacy.example.com", "*.legacy.example.com"}
	if !reflect.DeepEqual(cfg.AllowedOrigins, wantOrigins) {
		t.Fatalf("AllowedOrigins = %#v, want %#v", cfg.AllowedOrigins, wantOrigins)
	}

	for _, legacy := range []string{
		"FM_JWT_SECRET",
		"FM_USERS_admin",
		"FM_ALLOWED_ORIGINS",
		"FM_PORT",
		"FM_HOST",
		"FM_RATE_LIMIT_RPS",
		"FM_MAX_UPLOAD_MB",
		"FM_CHUNK_SIZE_MB",
	} {
		if !hasWarning(result.Warnings, legacy) {
			t.Fatalf("Warnings = %#v, want warning for %s", result.Warnings, legacy)
		}
	}
}

func TestLoadPrefersBoxBoxEnvironmentOverLegacyAliases(t *testing.T) {
	clearConfigEnv(t)
	configPath := writeMinimalConfig(t)

	t.Setenv("FM_JWT_SECRET", "legacy-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("FM_USERS_admin", testHashA)
	t.Setenv("BOXBOX_USERS_admin", testHashB)
	t.Setenv("FM_ALLOWED_ORIGINS", "https://legacy.example.com")
	t.Setenv("BOXBOX_ALLOWED_ORIGINS", "https://boxbox.example.com")
	t.Setenv("FM_PORT", "9091")
	t.Setenv("BOXBOX_PORT", "9092")

	result, err := LoadWithReport(configPath, false)
	if err != nil {
		t.Fatalf("LoadWithReport() error = %v", err)
	}
	cfg := result.Config

	if cfg.JWTSecret != "boxbox-secret-at-least-thirty-two-bytes" {
		t.Fatalf("JWTSecret = %q, want strong boxbox secret", cfg.JWTSecret)
	}
	if cfg.Users["admin"] != testHashB {
		t.Fatalf("Users[admin] = %q, want replacement test hash", cfg.Users["admin"])
	}
	if cfg.Port != 9092 {
		t.Fatalf("Port = %d, want 9092", cfg.Port)
	}
	wantOrigins := []string{"https://boxbox.example.com"}
	if !reflect.DeepEqual(cfg.AllowedOrigins, wantOrigins) {
		t.Fatalf("AllowedOrigins = %#v, want %#v", cfg.AllowedOrigins, wantOrigins)
	}

	for _, legacy := range []string{"FM_JWT_SECRET", "FM_USERS_admin", "FM_ALLOWED_ORIGINS", "FM_PORT"} {
		if !hasWarning(result.Warnings, legacy) {
			t.Fatalf("Warnings = %#v, want warning for %s", result.Warnings, legacy)
		}
	}
}

func TestLoadWarnsForDeprecatedConfigSearchPath(t *testing.T) {
	clearConfigEnv(t)
	tempDir := t.TempDir()
	newConfigDir := filepath.Join(tempDir, "boxbox")
	legacyConfigDir := filepath.Join(tempDir, "filemanager")
	if err := os.MkdirAll(legacyConfigDir, 0o755); err != nil {
		t.Fatalf("create legacy config dir: %v", err)
	}
	configPath := filepath.Join(legacyConfigDir, "config.yaml")
	content := []byte(`jwt_secret: unit-test-secret-at-least-thirty-two-bytes
users:
  admin: "$2a$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy"
mount_points:
  - name: home
    path: /tmp
    read_only: true
`)
	if err := os.WriteFile(configPath, content, 0o600); err != nil {
		t.Fatalf("write config: %v", err)
	}

	result, err := loadWithReport("", []configSearchPath{
		{Path: newConfigDir},
		{Path: legacyConfigDir, Legacy: true, Replacement: filepath.Join(newConfigDir, "config.yaml")},
	}, false)
	if err != nil {
		t.Fatalf("loadWithReport() error = %v", err)
	}

	if result.Config.JWTSecret != "unit-test-secret-at-least-thirty-two-bytes" {
		t.Fatalf("JWTSecret = %q, want strong unit-test secret", result.Config.JWTSecret)
	}
	if !hasWarning(result.Warnings, filepath.Join(legacyConfigDir, "config.yaml")) {
		t.Fatalf("Warnings = %#v, want warning for legacy config path", result.Warnings)
	}
}

func TestLoadResolvesDataDirectoryFromWorkingDirectory(t *testing.T) {
	for _, tc := range []struct {
		name      string
		fileValue string
		envValue  string
		want      string
	}{
		{name: "relative file", fileValue: "./state", want: "state"},
		{name: "relative environment overrides file", fileValue: "./file-state", envValue: "./env-state", want: "env-state"},
		{name: "absolute file", fileValue: "/data", want: "/data"},
		{name: "empty uses default", fileValue: "", want: DefaultDataDir},
	} {
		t.Run(tc.name, func(t *testing.T) {
			clearConfigEnv(t)
			workingDir := t.TempDir()
			t.Chdir(workingDir)
			configPath := writeMinimalConfig(t)
			file, err := os.OpenFile(configPath, os.O_APPEND|os.O_WRONLY, 0)
			if err != nil {
				t.Fatal(err)
			}
			if _, err := file.WriteString("data_dir: " + strconv.Quote(tc.fileValue) + "\n"); err != nil {
				file.Close()
				t.Fatal(err)
			}
			if err := file.Close(); err != nil {
				t.Fatal(err)
			}
			t.Setenv("BOXBOX_JWT_SECRET", "unit-test-secret-at-least-thirty-two-bytes")
			t.Setenv("BOXBOX_USERS_admin", testHashA)
			if tc.envValue != "" {
				t.Setenv("BOXBOX_DATA_DIR", tc.envValue)
			}

			cfg, err := Load(configPath)
			if err != nil {
				t.Fatal(err)
			}
			want := tc.want
			if !filepath.IsAbs(want) {
				want = filepath.Join(workingDir, want)
			}
			if cfg.DataDir != want {
				t.Fatalf("DataDir = %q, want %q", cfg.DataDir, want)
			}
		})
	}
}

func TestLoadRejectsFilesystemRootDataDirectory(t *testing.T) {
	t.Chdir(t.TempDir())
	workingDir, err := os.Getwd()
	if err != nil {
		t.Fatal(err)
	}
	root := filepath.VolumeName(workingDir) + string(filepath.Separator)
	relativeRoot, err := filepath.Rel(workingDir, root)
	if err != nil {
		t.Fatal(err)
	}

	for _, tc := range []struct {
		name  string
		value string
		link  bool
	}{
		{name: "absolute root", value: root},
		{name: "relative root", value: relativeRoot},
		{name: "symlink to root", link: true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			clearConfigEnv(t)
			value := tc.value
			if tc.link {
				value = filepath.Join(t.TempDir(), "root-alias")
				if err := os.Symlink(root, value); err != nil {
					t.Skipf("symlink unavailable: %v", err)
				}
			}
			t.Setenv("BOXBOX_JWT_SECRET", "unit-test-secret-at-least-thirty-two-bytes")
			t.Setenv("BOXBOX_USERS_admin", testHashA)
			t.Setenv("BOXBOX_DATA_DIR", value)

			cfg, err := Load(writeMinimalConfig(t))
			if err == nil || cfg != nil {
				t.Fatal("filesystem root was accepted as a private data directory")
			}
		})
	}
}

func writeMinimalConfig(t *testing.T) string {
	t.Helper()
	configPath := filepath.Join(t.TempDir(), "config.yaml")
	content := []byte(`mount_points:
  - name: home
    path: /tmp
    read_only: true
`)
	if err := os.WriteFile(configPath, content, 0o600); err != nil {
		t.Fatalf("write config: %v", err)
	}
	return configPath
}

func hasWarning(warnings []MigrationWarning, legacy string) bool {
	for _, warning := range warnings {
		if warning.Legacy == legacy {
			return true
		}
	}
	return false
}

func clearConfigEnv(t *testing.T) {
	t.Helper()

	for _, env := range os.Environ() {
		key := strings.SplitN(env, "=", 2)[0]
		if !strings.HasPrefix(key, "BOXBOX_") && !strings.HasPrefix(key, "FM_") && key != "CONFIG_PATH" {
			continue
		}

		value, existed := os.LookupEnv(key)
		if err := os.Unsetenv(key); err != nil {
			t.Fatalf("unset %s: %v", key, err)
		}
		t.Cleanup(func() {
			if existed {
				_ = os.Setenv(key, value)
			} else {
				_ = os.Unsetenv(key)
			}
		})
	}
}

func TestLoadReadsOIDCFromEnvironment(t *testing.T) {
	clearConfigEnv(t)
	configPath := writeMinimalConfig(t)
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_OIDC_ISSUER_URL", "https://auth.example.com")
	t.Setenv("BOXBOX_OIDC_CLIENT_ID", "boxbox")
	t.Setenv("BOXBOX_OIDC_CLIENT_SECRET", "secret")
	t.Setenv("BOXBOX_OIDC_REDIRECT_URL", "https://files.example.com/api/v1/auth/oidc/callback")
	t.Setenv("BOXBOX_OIDC_PROVIDER_NAME", "Authelia")
	t.Setenv("BOXBOX_OIDC_USERS", "Carol, dave")
	t.Setenv("BOXBOX_OIDC_DISABLE_PASSWORD_LOGIN", "true")

	result, err := LoadWithReport(configPath, false)
	if err != nil {
		t.Fatalf("LoadWithReport() error = %v", err)
	}
	oidc := result.Config.OIDC
	if !oidc.Enabled() || oidc.ClientID != "boxbox" || oidc.ClientSecret != "secret" || oidc.ProviderName != "Authelia" ||
		!oidc.DisablePasswordLogin || oidc.UsernameClaim != "preferred_username" ||
		!reflect.DeepEqual(oidc.Users, []string{"Carol", "dave"}) ||
		!reflect.DeepEqual(oidc.Scopes, []string{"openid", "profile", "email"}) {
		t.Fatalf("OIDC = %+v", oidc)
	}
}

func TestLocalIdentityIgnoresIncompleteOIDC(t *testing.T) {
	clearConfigEnv(t)
	configPath := writeMinimalConfig(t)
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_USERS_admin", testHashA)
	t.Setenv("BOXBOX_OIDC_ISSUER_URL", "https://auth.example.com")
	t.Setenv("BOXBOX_OIDC_DISABLE_PASSWORD_LOGIN", "not-a-bool")
	if _, err := LoadWithReport(configPath, false); err == nil {
		t.Fatal("server mode accepted incomplete OIDC configuration")
	}
	result, err := LoadWithReport(configPath, true)
	if err != nil {
		t.Fatal(err)
	}
	if result.Config.OIDC.Enabled() || result.Config.OIDC.DisablePasswordLogin {
		t.Fatal("local mode retained OIDC settings")
	}
}

func TestLoadReadsPublicURLFromEnvironment(t *testing.T) {
	clearConfigEnv(t)
	configPath := writeMinimalConfig(t)
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_USERS_admin", testHashA)
	t.Setenv("BOXBOX_PUBLIC_URL", "https://share.example.com/")

	result, err := LoadWithReport(configPath, false)
	if err != nil {
		t.Fatalf("LoadWithReport() error = %v", err)
	}
	if result.Config.PublicURL != "https://share.example.com" {
		t.Fatalf("PublicURL = %q, want trailing slash trimmed", result.Config.PublicURL)
	}
}

func TestLoadResolvesRelativeMountPathsFromConfigDir(t *testing.T) {
	clearConfigEnv(t)
	root := t.TempDir()
	configDir := filepath.Join(root, "backend")
	if err := os.MkdirAll(configDir, 0o755); err != nil {
		t.Fatalf("mkdir configDir: %v", err)
	}
	configPath := filepath.Join(configDir, "config.dev.yaml")
	absoluteMount := filepath.Join(root, "absolute")
	content := []byte(fmt.Sprintf(`mount_points:
  - name: project
    path: ..
    read_only: false
  - name: tmp
    path: %q
    read_only: false
`, absoluteMount))
	if err := os.WriteFile(configPath, content, 0o600); err != nil {
		t.Fatalf("write config: %v", err)
	}
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")

	cfg, err := Load(configPath)
	if err != nil {
		t.Fatalf("Load() error = %v", err)
	}
	if len(cfg.MountPoints) != 2 {
		t.Fatalf("MountPoints len = %d, want 2", len(cfg.MountPoints))
	}
	if cfg.MountPoints[0].Path != root {
		t.Fatalf("MountPoints[0].Path = %q, want %q", cfg.MountPoints[0].Path, root)
	}
	if cfg.MountPoints[1].Path != absoluteMount {
		t.Fatalf("MountPoints[1].Path = %q, want %q", cfg.MountPoints[1].Path, absoluteMount)
	}
}
