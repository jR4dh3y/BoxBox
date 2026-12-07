package middleware

import (
	"encoding/json"
	"net/http"
	"path"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// SetupGate rejects API and share routes until first-run setup is saved.
// Health checks stay open so a container can become ready, and the setup page
// can read its options and submit the account. Everything else under /api and
// /s is refused, including login, so files cannot be reached before a password exists.
func SetupGate(required func() bool) func(http.Handler) http.Handler {
	return func(next http.Handler) http.Handler {
		return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
			if required == nil || !required() || allowedDuringSetup(r.Method, r.URL.Path) {
				next.ServeHTTP(w, r)
				return
			}
			writeSetupRequired(w)
		})
	}
}

func allowedDuringSetup(method, rawPath string) bool {
	cleaned := path.Clean(rawPath)
	switch {
	case cleaned == "/health" || cleaned == "/api/v1/health":
		return true
	case method == http.MethodGet && cleaned == "/api/v1/auth/config":
		return true
	case method == http.MethodPost && cleaned == "/api/v1/auth/setup":
		return true
	case cleaned == "/api" || strings.HasPrefix(cleaned, "/api/"):
		return false
	case cleaned == "/s" || strings.HasPrefix(cleaned, "/s/"):
		return false
	default:
		return true
	}
}

func writeSetupRequired(w http.ResponseWriter) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(http.StatusForbidden)
	_ = json.NewEncoder(w).Encode(model.ErrorResponse{
		Error: "Finish setup in a browser before using this server.",
		Code:  model.ErrCodeSetupRequired,
	})
}
