package service

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"sync"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"golang.org/x/crypto/bcrypt"
)

func TestSetupSavesTheAccountOnceAndSignsIn(t *testing.T) {
	dir := t.TempDir()
	fsys := filesystem.NewOsFS()
	auth := newSetupAuth(t, dir)
	connect, err := NewConnectService(fsys, auth, ConnectServiceConfig{DataDir: dir})
	if err != nil {
		t.Fatal(err)
	}
	setup := NewSetup(fsys, dir, auth, SetupToken{}, connect.NoteAccount)
	const password = "setup-password"
	pair, err := setup.Complete("admin", password, password, "ignored")
	if err != nil {
		t.Fatal(err)
	}
	if pair.AccessToken == "" || pair.RefreshToken == "" {
		t.Fatal("setup did not sign the user in")
	}
	if setup.Required() {
		t.Fatal("setup still required")
	}
	if _, err := setup.Complete("other", password, password, ""); !errors.Is(err, ErrSetupComplete) {
		t.Fatalf("second setup = %v", err)
	}
	if _, err := connect.EnablePairing(context.Background(), "admin", password); err != nil {
		t.Fatalf("pairing after setup: %v", err)
	}

	stored, err := os.ReadFile(filepath.Join(dir, config.AdminAccountFileName))
	if err != nil {
		t.Fatal(err)
	}
	account, err := model.ParseAdminAccount(stored)
	if err != nil {
		t.Fatal(err)
	}
	if account.Username != "admin" || bcrypt.CompareHashAndPassword([]byte(account.PasswordHash), []byte(password)) != nil {
		t.Fatalf("stored account = %+v", account)
	}
	info, err := os.Stat(filepath.Join(dir, config.AdminAccountFileName))
	if err != nil {
		t.Fatal(err)
	}
	if info.Mode().Perm() != 0o600 {
		t.Fatalf("account mode = %o", info.Mode().Perm())
	}

	reloaded, err := NewAuthService(fsys, AuthServiceConfig{
		DataDir:   dir,
		JWTSecret: "0123456789abcdef0123456789abcdef",
		Users:     map[string]string{account.Username: account.PasswordHash},
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := reloaded.Login(context.Background(), "admin", password); err != nil {
		t.Fatalf("login after restart: %v", err)
	}
}

func TestSetupRejectsInputBeforeWriting(t *testing.T) {
	dir := t.TempDir()
	setup := NewSetup(filesystem.NewOsFS(), dir, newSetupAuth(t, dir), SetupToken{Value: "0123456789abcdef", Required: true}, nil)
	cases := []struct {
		name, user, password, confirm, token string
		want                                 error
	}{
		{"short password", "admin", "short", "short", "0123456789abcdef", ErrSetupPassword},
		{"mismatch", "admin", "setup-password", "setup-passwort", "0123456789abcdef", ErrSetupConfirm},
		{"bad name", " admin", "setup-password", "setup-password", "0123456789abcdef", ErrSetupUsername},
		{"bad token", "admin", "setup-password", "setup-password", "wrong-token-value", ErrSetupToken},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			if _, err := setup.Complete(test.user, test.password, test.confirm, test.token); !errors.Is(err, test.want) {
				t.Fatalf("Complete() = %v, want %v", err, test.want)
			}
		})
	}
	if _, err := os.Stat(filepath.Join(dir, config.AdminAccountFileName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("account file err = %v", err)
	}
	if _, err := setup.Complete("admin", "setup-password", "setup-password", "0123456789abcdef"); err != nil {
		t.Fatal(err)
	}
}

func TestSetupOneWinnerUnderConcurrentPosts(t *testing.T) {
	dir := t.TempDir()
	setup := NewSetup(filesystem.NewOsFS(), dir, newSetupAuth(t, dir), SetupToken{}, nil)
	const n = 8
	var wg sync.WaitGroup
	wg.Add(n)
	start := make(chan struct{})
	errorsSeen := make(chan error, n)
	for range n {
		go func() {
			defer wg.Done()
			<-start
			_, err := setup.Complete("admin", "setup-password", "setup-password", "")
			errorsSeen <- err
		}()
	}
	close(start)
	wg.Wait()
	close(errorsSeen)
	wins := 0
	for err := range errorsSeen {
		if err == nil {
			wins++
			continue
		}
		if !errors.Is(err, ErrSetupComplete) {
			t.Fatalf("concurrent setup = %v", err)
		}
	}
	if wins != 1 {
		t.Fatalf("wins = %d, want 1", wins)
	}
}

func TestSetupRefusesToReplaceAnExistingAccount(t *testing.T) {
	dir := t.TempDir()
	path := filepath.Join(dir, config.AdminAccountFileName)
	original := []byte(`{"version":1,"username":"ada","passwordHash":"$2a$10$N9qo8uLOickgx2ZMRZoMyeIjZAgcfl7p92ldGxad68LJZdL17lhWy"}`)
	if err := os.WriteFile(path, original, 0o600); err != nil {
		t.Fatal(err)
	}
	setup := NewSetup(filesystem.NewOsFS(), dir, newSetupAuth(t, dir), SetupToken{}, nil)
	if _, err := setup.Complete("admin", "setup-password", "setup-password", ""); !errors.Is(err, ErrSetupComplete) {
		t.Fatalf("Complete() = %v", err)
	}
	stored, err := os.ReadFile(path)
	if err != nil {
		t.Fatal(err)
	}
	if string(stored) != string(original) {
		t.Fatal("existing account was replaced")
	}
}

func TestSetupTokenFromEnvironment(t *testing.T) {
	t.Run("unset", func(t *testing.T) {
		t.Setenv("BOXBOX_SETUP_TOKEN", "placeholder")
		if err := os.Unsetenv("BOXBOX_SETUP_TOKEN"); err != nil {
			t.Fatal(err)
		}
		token, err := SetupTokenFromEnvironment()
		if err != nil || token.Required {
			t.Fatalf("token = %+v err = %v", token, err)
		}
	})
	t.Run("empty", func(t *testing.T) {
		t.Setenv("BOXBOX_SETUP_TOKEN", "  ")
		token, err := SetupTokenFromEnvironment()
		if err != nil || token.Required {
			t.Fatalf("token = %+v err = %v", token, err)
		}
	})
	t.Run("too short", func(t *testing.T) {
		t.Setenv("BOXBOX_SETUP_TOKEN", "short-token")
		if _, err := SetupTokenFromEnvironment(); !errors.Is(err, ErrSetupTokenConf) {
			t.Fatalf("err = %v", err)
		}
	})
	t.Run("configured", func(t *testing.T) {
		t.Setenv("BOXBOX_SETUP_TOKEN", "0123456789abcdef")
		token, err := SetupTokenFromEnvironment()
		if err != nil || !token.Required || token.Generated || token.Value != "0123456789abcdef" {
			t.Fatalf("token = %+v err = %v", token, err)
		}
	})
	t.Run("log", func(t *testing.T) {
		t.Setenv("BOXBOX_SETUP_TOKEN", "log")
		token, err := SetupTokenFromEnvironment()
		if err != nil || !token.Required || !token.Generated || len(token.Value) != 64 {
			t.Fatalf("token = %+v err = %v", token, err)
		}
	})
}

func newSetupAuth(t *testing.T, dir string) AuthService {
	t.Helper()
	auth, err := NewAuthService(filesystem.NewOsFS(), AuthServiceConfig{
		DataDir:   dir,
		JWTSecret: "0123456789abcdef0123456789abcdef",
	})
	if err != nil {
		t.Fatal(err)
	}
	return auth
}
