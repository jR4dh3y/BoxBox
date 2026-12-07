package main

import (
	"bytes"
	"encoding/json"
	"io"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

func TestServerSetupModeLocksRoutesUntilOneAccountIsSaved(t *testing.T) {
	t.Setenv("BOXBOX_SETUP_TOKEN", "server-setup-token")
	dataDir := t.TempDir()
	mount := t.TempDir()
	cfg := &model.ServerConfig{
		Host:        "127.0.0.1",
		DataDir:     dataDir,
		JWTSecret:   "0123456789abcdef0123456789abcdef",
		MountPoints: []model.MountPoint{{Name: "home", Path: mount}},
		MaxUploadMB: 10,
		ChunkSizeMB: 5,
	}
	app, err := initializeServer(cfg, false, false, nil)
	if err != nil {
		t.Fatal(err)
	}
	handler := app.server.Handler

	assertCode := func(method, path string, want int, wantCode string) {
		t.Helper()
		response := httptest.NewRecorder()
		handler.ServeHTTP(response, httptest.NewRequest(method, path, nil))
		if response.Code != want {
			t.Fatalf("%s %s status = %d body = %s, want %d", method, path, response.Code, response.Body.String(), want)
		}
		if wantCode == "" {
			return
		}
		var body model.ErrorResponse
		if err := json.Unmarshal(response.Body.Bytes(), &body); err != nil {
			t.Fatal(err)
		}
		if body.Code != wantCode {
			t.Fatalf("%s %s code = %s, want %s", method, path, body.Code, wantCode)
		}
	}

	assertCode(http.MethodGet, "/health", http.StatusOK, "")
	assertCode(http.MethodGet, "/api/v1/files/", http.StatusForbidden, model.ErrCodeSetupRequired)
	assertCode(http.MethodPost, "/api/v1/auth/login", http.StatusForbidden, model.ErrCodeSetupRequired)
	assertCode(http.MethodGet, "/s/token", http.StatusForbidden, model.ErrCodeSetupRequired)
	assertCode(http.MethodPost, "/api/v1/connect/redeem", http.StatusForbidden, model.ErrCodeSetupRequired)

	configResponse := httptest.NewRecorder()
	handler.ServeHTTP(configResponse, httptest.NewRequest(http.MethodGet, "/api/v1/auth/config", nil))
	var options struct {
		PasswordLogin bool `json:"passwordLogin"`
		Setup         *struct {
			TokenRequired bool `json:"tokenRequired"`
		} `json:"setup"`
	}
	if err := json.Unmarshal(configResponse.Body.Bytes(), &options); err != nil {
		t.Fatal(err)
	}
	if options.PasswordLogin || options.Setup == nil || !options.Setup.TokenRequired {
		t.Fatalf("auth config = %+v", options)
	}

	cross := httptest.NewRequest(http.MethodPost, "/api/v1/auth/setup", bytes.NewBufferString(`{"username":"admin","password":"setup-password","confirm":"setup-password"}`))
	cross.Host = "boxbox.example"
	cross.Header.Set("Origin", "https://evil.example")
	crossResponse := httptest.NewRecorder()
	handler.ServeHTTP(crossResponse, cross)
	if crossResponse.Code != http.StatusForbidden {
		t.Fatalf("cross-origin setup status = %d", crossResponse.Code)
	}
	if _, err := os.Stat(filepath.Join(dataDir, config.AdminAccountFileName)); !os.IsNotExist(err) {
		t.Fatalf("cross-origin setup wrote an account: %v", err)
	}

	untokened := httptest.NewRecorder()
	handler.ServeHTTP(untokened, httptest.NewRequest(http.MethodPost, "/api/v1/auth/setup", bytes.NewBufferString(`{"username":"admin","password":"setup-password","confirm":"setup-password"}`)))
	assertStatusCode(t, untokened, http.StatusForbidden, model.ErrCodeSetupToken)

	setupRequest := httptest.NewRequest(
		http.MethodPost,
		"http://boxbox.example/api/v1/auth/setup",
		bytes.NewBufferString(`{"username":"admin","password":"setup-password","confirm":"setup-password","token":"server-setup-token"}`),
	)
	setupResponse := httptest.NewRecorder()
	handler.ServeHTTP(setupResponse, setupRequest)
	if setupResponse.Code != http.StatusOK {
		t.Fatalf("setup status = %d body = %s", setupResponse.Code, setupResponse.Body.String())
	}
	var signedIn struct {
		AccessToken  string `json:"accessToken"`
		RefreshToken string `json:"refreshToken"`
	}
	if err := json.Unmarshal(setupResponse.Body.Bytes(), &signedIn); err != nil {
		t.Fatal(err)
	}
	if signedIn.AccessToken == "" {
		t.Fatal("setup did not return an access token")
	}
	if signedIn.RefreshToken != "" {
		t.Fatal("refresh token was exposed in JSON")
	}
	if len(setupResponse.Result().Cookies()) != 1 || !setupResponse.Result().Cookies()[0].HttpOnly {
		t.Fatalf("refresh cookie = %#v", setupResponse.Result().Cookies())
	}

	again := httptest.NewRecorder()
	handler.ServeHTTP(again, httptest.NewRequest(http.MethodPost, "/api/v1/auth/setup", bytes.NewBufferString(`{"username":"other","password":"setup-password","confirm":"setup-password"}`)))
	assertStatusCode(t, again, http.StatusConflict, model.ErrCodeSetupComplete)

	login := httptest.NewRecorder()
	handler.ServeHTTP(login, httptest.NewRequest(http.MethodPost, "/api/v1/auth/login", bytes.NewBufferString(`{"username":"admin","password":"setup-password"}`)))
	if login.Code != http.StatusOK {
		t.Fatalf("login after setup = %d body = %s", login.Code, login.Body.String())
	}
	assertCode(http.MethodGet, "/api/v1/files/", http.StatusUnauthorized, model.ErrCodeUnauthorized)

	stored, err := os.ReadFile(filepath.Join(dataDir, config.AdminAccountFileName))
	if err != nil {
		t.Fatal(err)
	}
	if _, err := model.ParseAdminAccount(stored); err != nil {
		t.Fatal(err)
	}
}

func assertStatusCode(t *testing.T, response *httptest.ResponseRecorder, want int, wantCode string) {
	t.Helper()
	if response.Code != want {
		body, _ := io.ReadAll(response.Body)
		t.Fatalf("status = %d body = %s, want %d", response.Code, body, want)
	}
	var payload model.ErrorResponse
	if err := json.Unmarshal(response.Body.Bytes(), &payload); err != nil {
		t.Fatal(err)
	}
	if payload.Code != wantCode {
		t.Fatalf("code = %s, want %s", payload.Code, wantCode)
	}
}
