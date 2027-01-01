package handler

import (
	"net/http"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// TrashHandler exposes bounded per-server Trash endpoints for web, mobile, and remote desktop clients.
type TrashHandler struct {
	trash *service.TrashService
}

// NewTrashHandler builds the /api/v1/trash handler.
func NewTrashHandler(trash *service.TrashService) *TrashHandler {
	return &TrashHandler{trash: trash}
}

// RegisterRoutes mounts /api/v1/trash endpoints.
func (h *TrashHandler) RegisterRoutes(r chi.Router) {
	r.Get("/", h.List)
	r.Post("/", h.MoveToTrash)
	r.Post("/restore", h.Restore)
	r.Post("/empty", h.Empty)
	r.Delete("/{id}", h.DeletePermanent)
}

// List returns non-expired Trash items visible to the authenticated user.
func (h *TrashHandler) List(w http.ResponseWriter, r *http.Request) {
	username := authcontext.Username(r.Context())
	items, err := h.trash.List(r.Context(), username)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, map[string]any{"items": items}, http.StatusOK)
}

// MoveToTrash moves one or more virtual paths into bounded server Trash.
func (h *TrashHandler) MoveToTrash(w http.ResponseWriter, r *http.Request) {
	username := authcontext.Username(r.Context())
	var req struct {
		Path  string   `json:"path,omitempty"`
		Paths []string `json:"paths,omitempty"`
	}
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	paths := req.Paths
	if len(paths) == 0 && req.Path != "" {
		paths = []string{req.Path}
	}
	if len(paths) == 0 {
		writeError(w, "At least one path is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	res, err := h.trash.MoveToTrash(r.Context(), username, paths)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, res, http.StatusOK)
}

// Restore restores a trashed item to its original path with explicit conflict handling.
func (h *TrashHandler) Restore(w http.ResponseWriter, r *http.Request) {
	username := authcontext.Username(r.Context())
	var req struct {
		ID       string                     `json:"id"`
		Conflict model.TrashRestoreConflict `json:"conflict,omitempty"`
	}
	if err := decodeJSONBody(w, r, &req); err != nil || req.ID == "" {
		writeError(w, "A Trash item ID is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	res, err := h.trash.Restore(r.Context(), username, req.ID, req.Conflict)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, res, http.StatusOK)
}

// DeletePermanent permanently removes one Trash item.
func (h *TrashHandler) DeletePermanent(w http.ResponseWriter, r *http.Request) {
	username := authcontext.Username(r.Context())
	id := chi.URLParam(r, "id")
	if id == "" {
		writeError(w, "A Trash item ID is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if err := h.trash.DeletePermanent(r.Context(), username, id); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// Empty permanently removes all Trash items visible to the authenticated user.
func (h *TrashHandler) Empty(w http.ResponseWriter, r *http.Request) {
	username := authcontext.Username(r.Context())
	removed, err := h.trash.Empty(r.Context(), username)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"removed": removed}, http.StatusOK)
}
