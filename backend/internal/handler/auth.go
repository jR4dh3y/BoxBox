package handler

import (
	"errors"
	"net/http"
	"net/url"
	"strings"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// AuthHandler handles authentication-related HTTP requests
type AuthHandler struct {
	authService   service.AuthService
	setup         *service.Setup
	secureCookies bool
}

// NewAuthHandler keeps the configured HTTPS callback policy across cookie rotation and deletion.
func NewAuthHandler(authService service.AuthService, redirectURL string) *AuthHandler {
	parsed, err := url.Parse(redirectURL)
	return &AuthHandler{
		authService:   authService,
		secureCookies: err == nil && parsed.Scheme == "https",
	}
}

// SetSetup attaches first-run setup. A nil setup still answers the route with
// "already complete" so a configured server does not offer the endpoint as missing.
func (h *AuthHandler) SetSetup(setup *service.Setup) {
	h.setup = setup
}

// RegisterRoutes registers auth routes on the given router
func (h *AuthHandler) RegisterRoutes(r chi.Router) {
	r.Post("/login", h.Login)
	r.Post("/refresh", h.Refresh)
	r.Post("/logout", h.Logout)
	r.Post("/setup", h.Setup)
}

// SetupRequest is the first-run account.
type SetupRequest struct {
	Username string `json:"username"`
	Password string `json:"password"`
	Confirm  string `json:"confirm"`
	Token    string `json:"token"`
	Avatar   string `json:"avatar,omitempty"`
}

// Setup handles first-run account creation.
// POST /api/v1/auth/setup
func (h *AuthHandler) Setup(w http.ResponseWriter, r *http.Request) {
	if !sameOriginRequest(r) {
		writeError(w, "Cross-origin authentication request rejected", "FORBIDDEN", http.StatusForbidden)
		return
	}
	if h.setup == nil {
		writeError(w, "Setup is already complete", model.ErrCodeSetupComplete, http.StatusConflict)
		return
	}
	var req SetupRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", "VALIDATION_ERROR", http.StatusBadRequest)
		return
	}
	tokenPair, err := h.setup.Complete(r.Context(), req.Username, req.Password, req.Confirm, req.Token, req.Avatar)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	setRefreshCookie(w, tokenPair.RefreshToken, tokenPair.RefreshExpiresAt, h.secureCookies || requestIsHTTPS(r))
	writeJSON(w, LoginResponse{
		AccessToken: tokenPair.AccessToken,
		ExpiresAt:   tokenPair.ExpiresAt.Format(time.RFC3339),
	}, http.StatusOK)
}

// LoginRequest represents the login request body
type LoginRequest struct {
	Username string `json:"username"`
	Password string `json:"password"`
}

// LoginResponse represents the login response body
type LoginResponse struct {
	AccessToken string `json:"accessToken"`
	ExpiresAt   string `json:"expiresAt"`
}

const refreshCookieName = "boxbox_refresh"

// Login handles user login requests
// POST /api/v1/auth/login
func (h *AuthHandler) Login(w http.ResponseWriter, r *http.Request) {
	if !sameOriginRequest(r) {
		writeError(w, "Cross-origin authentication request rejected", "FORBIDDEN", http.StatusForbidden)
		return
	}
	var req LoginRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", "VALIDATION_ERROR", http.StatusBadRequest)
		return
	}

	// Validate required fields
	if req.Username == "" || req.Password == "" {
		writeError(w, "Username and password are required", "VALIDATION_ERROR", http.StatusBadRequest)
		return
	}

	// Attempt login
	tokenPair, err := h.authService.LoginWithDevice(r.Context(), req.Username, req.Password, deviceLabelFromRequest(r))
	if err != nil {
		HandleServiceError(w, err)
		return
	}

	setRefreshCookie(w, tokenPair.RefreshToken, tokenPair.RefreshExpiresAt, h.secureCookies || requestIsHTTPS(r))
	resp := LoginResponse{
		AccessToken: tokenPair.AccessToken,
		ExpiresAt:   tokenPair.ExpiresAt.Format(time.RFC3339),
	}

	writeJSON(w, resp, http.StatusOK)
}

// Refresh handles token refresh requests
// POST /api/v1/auth/refresh
func (h *AuthHandler) Refresh(w http.ResponseWriter, r *http.Request) {
	if !sameOriginRequest(r) {
		writeError(w, "Cross-origin authentication request rejected", "FORBIDDEN", http.StatusForbidden)
		return
	}
	refreshToken, err := h.refreshTokenFromCookie(r)
	if err != nil {
		clearRefreshCookie(w, h.secureCookies || requestIsHTTPS(r))
		HandleServiceError(w, service.ErrInvalidToken)
		return
	}

	// Attempt refresh
	tokenPair, err := h.authService.Refresh(r.Context(), refreshToken)
	if err != nil {
		if isTerminalAuthError(err) {
			clearRefreshCookie(w, h.secureCookies || requestIsHTTPS(r))
		}
		HandleServiceError(w, err)
		return
	}

	setRefreshCookie(w, tokenPair.RefreshToken, tokenPair.RefreshExpiresAt, h.secureCookies || requestIsHTTPS(r))
	resp := LoginResponse{
		AccessToken: tokenPair.AccessToken,
		ExpiresAt:   tokenPair.ExpiresAt.Format(time.RFC3339),
	}

	writeJSON(w, resp, http.StatusOK)
}

// Logout handles user logout requests
// POST /api/v1/auth/logout
func (h *AuthHandler) Logout(w http.ResponseWriter, r *http.Request) {
	if !sameOriginRequest(r) {
		writeError(w, "Cross-origin authentication request rejected", "FORBIDDEN", http.StatusForbidden)
		return
	}
	refreshToken, err := h.refreshTokenFromCookie(r)
	if err != nil {
		clearRefreshCookie(w, h.secureCookies || requestIsHTTPS(r))
		HandleServiceError(w, service.ErrInvalidToken)
		return
	}

	if err := h.authService.Logout(r.Context(), refreshToken); err != nil {
		if isTerminalAuthError(err) {
			clearRefreshCookie(w, h.secureCookies || requestIsHTTPS(r))
		}
		HandleServiceError(w, err)
		return
	}

	clearRefreshCookie(w, h.secureCookies || requestIsHTTPS(r))
	writeJSON(w, map[string]string{"message": "Logged out successfully"}, http.StatusOK)
}

func (h *AuthHandler) refreshTokenFromCookie(r *http.Request) (string, error) {
	cookie, err := r.Cookie(refreshCookieName)
	if err != nil || cookie.Value == "" {
		return "", http.ErrNoCookie
	}
	return cookie.Value, nil
}

func setRefreshCookie(w http.ResponseWriter, token string, expiresAt time.Time, secure bool) {
	http.SetCookie(w, &http.Cookie{
		Name:     refreshCookieName,
		Value:    token,
		Path:     "/api/v1/auth",
		Expires:  expiresAt,
		MaxAge:   max(1, int(time.Until(expiresAt).Seconds())),
		HttpOnly: true,
		Secure:   secure,
		SameSite: http.SameSiteStrictMode,
	})
}

func clearRefreshCookie(w http.ResponseWriter, secure bool) {
	http.SetCookie(w, &http.Cookie{
		Name:     refreshCookieName,
		Value:    "",
		Path:     "/api/v1/auth",
		Expires:  time.Unix(1, 0),
		MaxAge:   -1,
		HttpOnly: true,
		Secure:   secure,
		SameSite: http.SameSiteStrictMode,
	})
}
func isTerminalAuthError(err error) bool {
	return errors.Is(err, service.ErrInvalidToken) ||
		errors.Is(err, service.ErrTokenExpired) ||
		errors.Is(err, service.ErrTokenRevoked) ||
		errors.Is(err, service.ErrSessionRecoveryRequired)
}

func requestIsHTTPS(r *http.Request) bool {
	return r.TLS != nil || strings.EqualFold(r.Header.Get("X-Forwarded-Proto"), "https")
}

func sameOriginRequest(r *http.Request) bool {
	origin := r.Header.Get("Origin")
	if origin == "" {
		return true
	}
	parsed, err := url.Parse(origin)
	return err == nil && parsed.Host != "" && strings.EqualFold(parsed.Host, r.Host)
}

func deviceLabelFromRequest(r *http.Request) string {
	ua := r.UserAgent()
	if ua == "" {
		return "Web browser"
	}
	browser := "Web browser"
	switch {
	case strings.Contains(ua, "Firefox/"):
		browser = "Firefox"
	case strings.Contains(ua, "Edg/"):
		browser = "Edge"
	case strings.Contains(ua, "Chrome/"):
		browser = "Chrome"
	case strings.Contains(ua, "Safari/"):
		browser = "Safari"
	}
	osName := ""
	switch {
	case strings.Contains(ua, "iPhone"), strings.Contains(ua, "iPad"):
		osName = "iOS"
	case strings.Contains(ua, "Android"):
		osName = "Android"
	case strings.Contains(ua, "Windows"):
		osName = "Windows"
	case strings.Contains(ua, "Macintosh"), strings.Contains(ua, "Mac OS"):
		osName = "macOS"
	case strings.Contains(ua, "Linux"):
		osName = "Linux"
	}
	if osName != "" {
		return browser + " on " + osName
	}
	return browser
}
