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
	var savedAvatar string
	setup := NewSetup(fsys, dir, auth, testSetupToken, func(username, avatar string) {
		connect.NoteAccount(username)
		savedAvatar = avatar
	})
	const password = "setup-password"
	pair, err := setup.Complete(context.Background(), "admin", password, password, testSetupToken, "catbot")
	if err != nil {
		t.Fatal(err)
	}
	if savedAvatar != "catbot" {
		t.Fatalf("savedAvatar = %q, want catbot", savedAvatar)
	}
	if pair.AccessToken == "" || pair.RefreshToken == "" {
		t.Fatal("setup did not sign the user in")
	}
	if setup.Required() {
		t.Fatal("setup still required")
	}
	if _, err := setup.Complete(context.Background(), "other", password, password, "", ""); !errors.Is(err, ErrSetupComplete) {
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
	setup := NewSetup(filesystem.NewOsFS(), dir, newSetupAuth(t, dir), testSetupToken, nil)
	cases := []struct {
		name, user, password, confirm, token, avatar string
		want                                         error
	}{
		{"short password", "admin", "short", "short", testSetupToken, "", ErrSetupPassword},
		{"mismatch", "admin", "setup-password", "setup-passwort", testSetupToken, "", ErrSetupConfirm},
		{"bad name", " admin", "setup-password", "setup-password", testSetupToken, "", ErrSetupUsername},
		{"bad token", "admin", "setup-password", "setup-password", "wrong-token-value", "", ErrSetupToken},
		{"removed avatar", "admin", "setup-password", "setup-password", testSetupToken, "cloud", ErrInvalidProfile},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			if _, err := setup.Complete(context.Background(), test.user, test.password, test.confirm, test.token, test.avatar); !errors.Is(err, test.want) {
				t.Fatalf("Complete() = %v, want %v", err, test.want)
			}
		})
	}
	if _, err := os.Stat(filepath.Join(dir, config.AdminAccountFileName)); !errors.Is(err, os.ErrNotExist) {
		t.Fatalf("account file err = %v", err)
	}
	if _, err := setup.Complete(context.Background(), "admin", "setup-password", "setup-password", testSetupToken, "fox"); err != nil {
		t.Fatal(err)
	}
}

func TestSetupOneWinnerUnderConcurrentPosts(t *testing.T) {
	dir := t.TempDir()
	setup := NewSetup(filesystem.NewOsFS(), dir, newSetupAuth(t, dir), testSetupToken, nil)
	const n = 8
	var wg sync.WaitGroup
	wg.Add(n)
	start := make(chan struct{})
	errorsSeen := make(chan error, n)
	for range n {
		go func() {
			defer wg.Done()
			<-start
			_, err := setup.Complete(context.Background(), "admin", "setup-password", "setup-password", testSetupToken, "")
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
	setup := NewSetup(filesystem.NewOsFS(), dir, newSetupAuth(t, dir), testSetupToken, nil)
	if _, err := setup.Complete(context.Background(), "admin", "setup-password", "setup-password", testSetupToken, ""); !errors.Is(err, ErrSetupComplete) {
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

const testSetupToken = "0123456789abcdef"

func TestSetupTokenIsGeneratedWhenUnset(t *testing.T) {
	t.Setenv("BOXBOX_SETUP_TOKEN", "")
	first, generated, err := SetupTokenFromEnvironment()
	if err != nil || !generated || len(first) != 32 {
		t.Fatalf("token = %q generated = %v err = %v", first, generated, err)
	}
	second, _, _ := SetupTokenFromEnvironment()
	if first == second {
		t.Fatal("generated tokens repeat")
	}
	t.Setenv("BOXBOX_SETUP_TOKEN", " "+testSetupToken+" ")
	if token, generated, _ := SetupTokenFromEnvironment(); token != testSetupToken || generated {
		t.Fatalf("token = %q generated = %v", token, generated)
	}
	for _, weak := range []string{"log", "1234", "éééééééé"} {
		t.Setenv("BOXBOX_SETUP_TOKEN", weak)
		if _, _, err := SetupTokenFromEnvironment(); err == nil {
			t.Fatalf("accepted the short token %q", weak)
		}
	}
	long := "éééééééééééééééé"
	t.Setenv("BOXBOX_SETUP_TOKEN", long)
	if token, generated, err := SetupTokenFromEnvironment(); err != nil || generated || token != long {
		t.Fatalf("token = %q generated = %v err = %v", token, generated, err)
	}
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

type failingSignIn struct{ AuthService }

func (failingSignIn) LoginSSO(context.Context, string) (*TokenPair, error) {
	return nil, errors.New("session store is unavailable")
}

func TestSetupKeepsTheAccountWhenSignInFails(t *testing.T) {
	dir := t.TempDir()
	fsys := filesystem.NewOsFS()
	auth := newSetupAuth(t, dir)
	connect, err := NewConnectService(fsys, auth, ConnectServiceConfig{DataDir: dir})
	if err != nil {
		t.Fatal(err)
	}
	setup := NewSetup(fsys, dir, failingSignIn{auth}, testSetupToken, func(username, _ string) {
		connect.NoteAccount(username)
	})
	const password = "setup-password"
	if _, err := setup.Complete(context.Background(), "admin", password, password, testSetupToken, ""); !errors.Is(err, ErrSetupSignIn) {
		t.Fatalf("Complete() = %v", err)
	}
	if setup.Required() {
		t.Fatal("setup reopened after the account was saved")
	}
	if _, err := auth.Login(context.Background(), "admin", password); err != nil {
		t.Fatalf("login after failed setup sign-in: %v", err)
	}
	if _, err := connect.EnablePairing(context.Background(), "admin", password); err != nil {
		t.Fatalf("pairing after failed setup sign-in: %v", err)
	}
}
