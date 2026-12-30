package handler

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"image"
	"image/jpeg"
	"net/http"
	"net/http/httptest"
	"reflect"
	"strings"
	"testing"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
	"golang.org/x/crypto/bcrypt"
)

func TestAccountProfileArt(t *testing.T) {
	cfg := service.PeopleServiceConfig{DataDir: t.TempDir(), SSOUsers: []string{"alice", "bob"}}
	request := func(user, method, body string, status int) model.ProfileArt {
		t.Helper()
		people, err := service.NewPeopleService(filesystem.NewOsFS(), cfg)
		if err != nil {
			t.Fatal(err)
		}
		router := chi.NewRouter()
		router.Route("/auth", NewPeopleHandler(people, nil, nil, nil, "", false).RegisterSessionRoutes)
		response := httptest.NewRecorder()
		router.ServeHTTP(response, newShareManagementRequestForUser(user, method, "/auth/me/profile?username=bob", strings.NewReader(body)))
		if response.Code != status {
			t.Fatalf("%s: got %d, want %d: %s", method, response.Code, status, response.Body.String())
		}
		var art model.ProfileArt
		if status == http.StatusOK {
			if err := json.Unmarshal(response.Body.Bytes(), &art); err != nil {
				t.Fatal(err)
			}
			if response.Header().Get("Cache-Control") != "private, no-store" {
				t.Fatal("profile may be cached")
			}
		}
		return art
	}
	var photo bytes.Buffer
	if err := jpeg.Encode(&photo, image.NewRGBA(image.Rect(0, 0, 16, 16)), nil); err != nil {
		t.Fatal(err)
	}
	src := "data:image/jpeg;base64," + base64.StdEncoding.EncodeToString(photo.Bytes())
	for _, cover := range []model.ProfileCover{
		{Kind: "emoji", Emoji: []string{"👩🏽‍💻", "🇮🇳"}, Layout: "orbit", Color: "mint", Size: 9},
		{Kind: "photo", Image: src},
		{Kind: "emoji", Emoji: []string{"🌼", "🐝"}, Layout: "wave", Color: "auto", Size: 2},
	} {
		art := model.ProfileArt{Photo: src, Cover: cover}
		body, err := json.Marshal(art)
		if err != nil {
			t.Fatal(err)
		}
		request("alice", "PUT", string(body), 204)
		for _, invalid := range []string{
			`{"photo":"https://example.org/photo","cover":{"kind":"default"}}`,
			`{"cover":{"kind":"photo","image":"data:image/jpeg;base64,YQ=="}}`,
			`{"cover":{"kind":"emoji","emoji":[],"layout":"wave","color":"auto","size":2}}`,
			`{"cover":{"kind":"emoji","emoji":["🌼"],"layout":"other","color":"auto","size":2}}`,
			`{"cover":{"kind":"emoji","emoji":["🌼"],"layout":"orbit","color":"unknown","size":2}}`,
			`{"cover":{"kind":"emoji","emoji":["🌼"],"layout":"orbit","color":"auto","size":10}}`,
			`{"cover":{"kind":"default","image":"hidden"}}`,
			`{"cover":{"kind":"default"},"username":"bob"}`,
		} {
			request("alice", "PUT", invalid, 400)
		}
		if got := request("alice", "GET", "", 200); !reflect.DeepEqual(got, art) {
			t.Fatal("saved profile did not survive reloading or an invalid edit")
		}
		if got := request("bob", "GET", "", 200); got.Photo != "" || got.Cover.Kind != "default" {
			t.Fatal("another account inherited a photo or cover")
		}
	}
	request("alice", "PUT", `{"photo":"","cover":{"kind":"default"}}`, 204)
	if got := request("alice", "GET", "", 200); got.Photo != "" || got.Cover.Kind != "default" {
		t.Fatal("profile did not reset")
	}
}

func TestUpdateOwnDisplayName(t *testing.T) {
	cfg := service.PeopleServiceConfig{DataDir: t.TempDir(), SSOUsers: []string{"alice", "bob"}}
	people, err := service.NewPeopleService(filesystem.NewOsFS(), cfg)
	if err != nil {
		t.Fatal(err)
	}
	router := chi.NewRouter()
	router.Route("/auth", NewPeopleHandler(people, nil, nil, nil, "", false).RegisterSessionRoutes)

	// Save cover art first to verify updating displayName does not shift the profile file path.
	saveArt := httptest.NewRecorder()
	router.ServeHTTP(saveArt, newShareManagementRequestForUser("alice", http.MethodPut, "/auth/me/profile", strings.NewReader(`{"photo":"","cover":{"kind":"emoji","emoji":["🌼"],"layout":"wave","color":"auto","size":4}}`)))
	if saveArt.Code != http.StatusNoContent {
		t.Fatalf("save art: got %d", saveArt.Code)
	}

	for _, bad := range []string{
		`{}`,
		`{"displayName":""}`,
		`{"displayName":"   "}`,
		`{"displayName":"bad\nname"}`,
		`{"displayName":"` + strings.Repeat("a", 81) + `"}`,
		`{"avatar":"cloud"}`,
		`{"avatar":"whale"}`,
		`{"displayName":"Alice","role":"owner"}`,
	} {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, newShareManagementRequestForUser("alice", http.MethodPatch, "/auth/me", strings.NewReader(bad)))
		if rec.Code != http.StatusBadRequest {
			t.Fatalf("bad body %s: got %d, want 400", bad, rec.Code)
		}
	}

	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, newShareManagementRequestForUser("alice", http.MethodPatch, "/auth/me", strings.NewReader(`{"displayName":"  Alice Chen  ","avatar":"catbot"}`)))
	if rec.Code != http.StatusOK {
		t.Fatalf("update profile: got %d: %s", rec.Code, rec.Body.String())
	}
	var updated struct {
		DisplayName string `json:"displayName"`
		Avatar      string `json:"avatar"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &updated); err != nil || updated.DisplayName != "Alice Chen" || updated.Avatar != "catbot" {
		t.Fatalf("unexpected update response: %s (%v)", rec.Body.String(), err)
	}

	// Avatar-only update keeps the existing display name intact.
	avatarOnly := httptest.NewRecorder()
	router.ServeHTTP(avatarOnly, newShareManagementRequestForUser("alice", http.MethodPatch, "/auth/me", strings.NewReader(`{"avatar":"unicorn"}`)))
	if avatarOnly.Code != http.StatusOK {
		t.Fatalf("update avatar only: got %d: %s", avatarOnly.Code, avatarOnly.Body.String())
	}

	// Reopen from disk to confirm persistence, isolation, and preserved profile art.
	reopened, err := service.NewPeopleService(filesystem.NewOsFS(), cfg)
	if err != nil {
		t.Fatal(err)
	}
	if name, avatar := reopened.ProfileOf("alice"); name != "Alice Chen" || avatar != "unicorn" {
		t.Fatalf("alice profile = (%q, %q), want (Alice Chen, unicorn)", name, avatar)
	}
	if name, avatar := reopened.ProfileOf("bob"); name != "bob" || avatar != "" {
		t.Fatalf("bob profile = (%q, %q), want (bob, \"\")", name, avatar)
	}
	art, err := reopened.ProfileArt("alice")
	if err != nil || art.Cover.Kind != "emoji" {
		t.Fatalf("alice profile art lost after rename: %+v (%v)", art, err)
	}

	// Owner edit through UpdatePerson populating CreatedAt must not shift the profile art key.
	reopenedWithOwner, err := service.NewPeopleService(filesystem.NewOsFS(), service.PeopleServiceConfig{
		DataDir:          cfg.DataDir,
		SSOUsers:         []string{"alice", "bob"},
		DeclarativeOwner: []string{"bob"},
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := reopenedWithOwner.UpdatePerson(t.Context(), "bob", "alice", service.UpdatePersonRequest{
		DisplayName: "Alice C.",
		Role:        model.RoleMember,
	}); err != nil {
		t.Fatalf("update person: %v", err)
	}
	artAfterUpdate, err := reopenedWithOwner.ProfileArt("alice")
	if err != nil || artAfterUpdate.Cover.Kind != "emoji" {
		t.Fatalf("alice profile art lost after owner edit: %+v (%v)", artAfterUpdate, err)
	}

	// Removing a configured user after they edited their profile must revoke paired desktop access on restart.
	hash, err := bcrypt.GenerateFromPassword([]byte("alice-secret"), bcrypt.MinCost)
	if err != nil {
		t.Fatal(err)
	}
	aliceUsers := map[string]string{"alice": string(hash)}
	authBefore, err := service.NewAuthService(filesystem.NewOsFS(), service.AuthServiceConfig{
		DataDir:   cfg.DataDir,
		JWTSecret: "0123456789abcdef0123456789abcdef",
		Users:     aliceUsers,
	})
	if err != nil {
		t.Fatal(err)
	}
	connectBefore, err := service.NewConnectService(filesystem.NewOsFS(), authBefore, service.ConnectServiceConfig{
		DataDir: cfg.DataDir,
		Users:   aliceUsers,
	})
	if err != nil {
		t.Fatal(err)
	}
	pairing, err := connectBefore.EnablePairing(t.Context(), "alice", "alice-secret")
	if err != nil {
		t.Fatalf("enable pairing: %v", err)
	}
	redeemed, err := connectBefore.Redeem(pairing.Code, "Alice Desktop")
	if err != nil {
		t.Fatalf("redeem pairing: %v", err)
	}
	// Simulate restart after removing alice from config: only bob remains.
	connectAfter, err := service.NewConnectService(filesystem.NewOsFS(), nil, service.ConnectServiceConfig{
		DataDir: cfg.DataDir,
	})
	if err != nil {
		t.Fatal(err)
	}
	afterRemoval, err := service.NewPeopleService(filesystem.NewOsFS(), service.PeopleServiceConfig{
		DataDir:  cfg.DataDir,
		SSOUsers: []string{"bob"},
		Connect:  connectAfter,
	})
	if err != nil {
		t.Fatal(err)
	}
	if afterRemoval.AccountExists("alice") {
		t.Fatal("removed configured user with profile edits should not still exist as an account")
	}
	if _, err := connectAfter.ValidateClientCredential(redeemed.Credential); err == nil {
		t.Fatal("removed configured user's paired desktop credential must not remain valid")
	}
}
