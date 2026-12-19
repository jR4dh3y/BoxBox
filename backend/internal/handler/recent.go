package handler

import (
	"net/http"

	"github.com/go-chi/chi/v5"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// RecentHandler serves the signed-in account's recently used files. It has its
// own route group because /files/{path} may start with a mount named "recent".
type RecentHandler struct {
	recent *service.RecentFiles
}

func NewRecentHandler(recent *service.RecentFiles) *RecentHandler {
	return &RecentHandler{recent: recent}
}

func (h *RecentHandler) RegisterRoutes(r chi.Router) {
	r.Get("/", h.List)
	r.Post("/", h.Record)
	r.Delete("/", h.Clear)
}

func recentUser(w http.ResponseWriter, r *http.Request) (string, bool) {
	username := authcontext.Username(r.Context())
	if username == "" {
		writeError(w, "Authentication required", model.ErrCodeUnauthorized, http.StatusUnauthorized)
	}
	return username, username != ""
}

// List handles GET /api/v1/recent
func (h *RecentHandler) List(w http.ResponseWriter, r *http.Request) {
	username, ok := recentUser(w, r)
	if !ok {
		return
	}
	files, err := h.recent.List(r.Context(), username)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, model.RecentFilesResponse{Files: files}, http.StatusOK)
}

// Record handles POST /api/v1/recent with {"paths": [...]}
func (h *RecentHandler) Record(w http.ResponseWriter, r *http.Request) {
	username, ok := recentUser(w, r)
	if !ok {
		return
	}
	var request model.RecentFilesRequest
	if err := decodeJSONBody(w, r, &request); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if err := h.recent.Record(r.Context(), username, request.Paths); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// Clear handles DELETE /api/v1/recent
func (h *RecentHandler) Clear(w http.ResponseWriter, r *http.Request) {
	username, ok := recentUser(w, r)
	if !ok {
		return
	}
	if err := h.recent.Clear(username); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}
