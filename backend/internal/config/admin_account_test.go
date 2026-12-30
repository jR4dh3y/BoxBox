package config

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"
)

func TestLoadUsesSavedAdminWhenNoHashIsConfigured(t *testing.T) {
	clearConfigEnv(t)
	dataDir := t.TempDir()
	writeAdminAccount(t, dataDir, "admin", testHashA)
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_DATA_DIR", dataDir)

	result, err := LoadWithReport(writeMinimalConfig(t), false)
	if err != nil {
		t.Fatal(err)
	}
	if result.SavedAdmin != "admin" || result.Config.Users["admin"] != testHashA || result.Config.NeedsSetup() {
		t.Fatalf("saved admin = %q users = %#v setup = %v", result.SavedAdmin, result.Config.Users, result.Config.NeedsSetup())
	}
}

func TestLoadIgnoresSavedAdminWhenAHashIsConfigured(t *testing.T) {
	clearConfigEnv(t)
	dataDir := t.TempDir()
	writeAdminAccount(t, dataDir, "admin", testHashA)
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_DATA_DIR", dataDir)
	t.Setenv("BOXBOX_USERS_bob", testHashB)

	result, err := LoadWithReport(writeMinimalConfig(t), false)
	if err != nil {
		t.Fatal(err)
	}
	_, savedPresent := result.Config.Users["admin"]
	if result.SavedAdmin != "" || result.Config.Users["bob"] != testHashB || savedPresent {
		t.Fatalf("configured hash did not win: saved=%q users=%#v", result.SavedAdmin, result.Config.Users)
	}
}

func TestLoadRejectsADamagedSavedAdmin(t *testing.T) {
	clearConfigEnv(t)
	dataDir := t.TempDir()
	if err := os.WriteFile(filepath.Join(dataDir, AdminAccountFileName), []byte("{"), 0o600); err != nil {
		t.Fatal(err)
	}
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_DATA_DIR", dataDir)
	if _, err := LoadWithReport(writeMinimalConfig(t), false); err == nil {
		t.Fatal("damaged admin account was accepted")
	}
}

func TestLoadStartsInSetupWhenNothingIsConfigured(t *testing.T) {
	clearConfigEnv(t)
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_DATA_DIR", t.TempDir())
	result, err := LoadWithReport(writeMinimalConfig(t), false)
	if err != nil {
		t.Fatal(err)
	}
	if !result.Config.NeedsSetup() || result.SavedAdmin != "" {
		t.Fatalf("setup = %v saved = %q", result.Config.NeedsSetup(), result.SavedAdmin)
	}
}

func TestNASRestoresSetupOwnerOnlyAfterHandoff(t *testing.T) {
	clearConfigEnv(t)
	dataDir := t.TempDir()
	writeAdminAccount(t, dataDir, "admin", testHashA)
	configPath := filepath.Join(t.TempDir(), "config.yaml")
	content := []byte(`
mount_points:
  - name: home
    path: /tmp
nas:
  service_uid: 10001
  service_gid: 10001
  identities:
    admin:
      uid: 1000
      gid: 1000
`)
	if err := os.WriteFile(configPath, content, 0o600); err != nil {
		t.Fatal(err)
	}
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_DATA_DIR", dataDir)
	loaded, err := LoadWithReport(configPath, false)
	if err != nil || !loaded.Config.NeedsSetup() {
		t.Fatalf("supervisor must leave account loading to the API: %v", err)
	}
	var wire bytes.Buffer
	if err := loaded.Encode(&wire); err != nil {
		t.Fatal(err)
	}
	api, err := Decode(&wire)
	if err != nil || api.SavedAdmin != "admin" || api.Config.Users["admin"] != testHashA || api.Config.NeedsSetup() {
		t.Fatalf("API did not restore the setup account: %v", err)
	}
}

func writeAdminAccount(t *testing.T, dataDir, username, hash string) {
	t.Helper()
	body := []byte(`{"username":"` + username + `","passwordHash":"` + hash + `"}`)
	if err := os.WriteFile(filepath.Join(dataDir, AdminAccountFileName), body, 0o600); err != nil {
		t.Fatal(err)
	}
}

func TestLoadRejectsADanglingSavedAdminSymlink(t *testing.T) {
	clearConfigEnv(t)
	dataDir := t.TempDir()
	if err := os.Symlink(filepath.Join(dataDir, "missing"), filepath.Join(dataDir, AdminAccountFileName)); err != nil {
		t.Fatal(err)
	}
	t.Setenv("BOXBOX_JWT_SECRET", "boxbox-secret-at-least-thirty-two-bytes")
	t.Setenv("BOXBOX_DATA_DIR", dataDir)
	if _, err := LoadWithReport(writeMinimalConfig(t), false); err == nil {
		t.Fatal("dangling symlink opened setup")
	}
}
