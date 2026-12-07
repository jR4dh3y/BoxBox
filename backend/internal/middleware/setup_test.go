package middleware

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

func TestSetupGateLocksRoutesUntilSetupIsDone(t *testing.T) {
	required := true
	handler := SetupGate(func() bool { return required })(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		w.WriteHeader(http.StatusNoContent)
	}))

	locked := []string{
		"GET /api/v1/files/",
		"POST /api/v1/auth/login",
		"POST /api/v1/auth/refresh",
		"GET /api/v1/share/token",
		"GET /s/token",
		"GET /api/v1/auth/setup/../files/",
		"POST /api/v1/connect/redeem",
	}
	for _, request := range locked {
		method, path := splitRequest(request)
		response := httptest.NewRecorder()
		handler.ServeHTTP(response, httptest.NewRequest(method, path, nil))
		if response.Code != http.StatusForbidden {
			t.Fatalf("%s status = %d, want 403", request, response.Code)
		}
		var body model.ErrorResponse
		if err := json.Unmarshal(response.Body.Bytes(), &body); err != nil {
			t.Fatal(err)
		}
		if body.Code != model.ErrCodeSetupRequired {
			t.Fatalf("%s code = %s", request, body.Code)
		}
	}

	open := []string{
		"GET /health",
		"GET /api/v1/health",
		"GET /api/v1/auth/config",
		"POST /api/v1/auth/setup",
		"GET /setup",
		"GET /",
	}
	for _, request := range open {
		method, path := splitRequest(request)
		response := httptest.NewRecorder()
		handler.ServeHTTP(response, httptest.NewRequest(method, path, nil))
		if response.Code != http.StatusNoContent {
			t.Fatalf("%s status = %d, want the route to proceed", request, response.Code)
		}
	}

	required = false
	response := httptest.NewRecorder()
	handler.ServeHTTP(response, httptest.NewRequest(http.MethodGet, "/api/v1/files/", nil))
	if response.Code != http.StatusNoContent {
		t.Fatalf("after setup status = %d", response.Code)
	}
}

func splitRequest(request string) (string, string) {
	for i, char := range request {
		if char == ' ' {
			return request[:i], request[i+1:]
		}
	}
	return http.MethodGet, request
}
