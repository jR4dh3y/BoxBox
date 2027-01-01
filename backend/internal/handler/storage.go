package handler

import (
	"net/http"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// StorageHandler exposes owner-only server storage overview, lazy subfolders,
// atomic rescan, GUI mount management, Missing a drive? diagnostics, and per-mount Trash policies.
type StorageHandler struct {
	mounts *service.MountRegistry
	people *service.PeopleService
	trash  *service.TrashService
}

// NewStorageHandler constructs the /api/v1/storage handler.
func NewStorageHandler(mounts *service.MountRegistry, people *service.PeopleService, trash *service.TrashService) *StorageHandler {
	return &StorageHandler{
		mounts: mounts,
		people: people,
		trash:  trash,
	}
}

// RegisterRoutes mounts /api/v1/storage endpoints.
func (h *StorageHandler) RegisterRoutes(r chi.Router) {
	r.Get("/", h.Overview)
	r.Get("/drives", h.Drives)
	r.Post("/rescan", h.Rescan)
	r.Get("/subfolders", h.Subfolders)
	r.Post("/diagnose", h.DiagnoseMissingDrive)
	r.Post("/mounts", h.AddMount)
	r.Patch("/mounts/{name}", h.UpdateMount)
	r.Delete("/mounts/{name}", h.RemoveMount)
	r.Post("/mounts/{name}/trash-policy/preview", h.PreviewTrashPolicy)
	r.Put("/mounts/{name}/trash-policy", h.UpdateTrashPolicy)
}

func (h *StorageHandler) requireOwner(w http.ResponseWriter, r *http.Request) bool {
	if err := h.people.RequireOwner(authcontext.Username(r.Context())); err != nil {
		HandleServiceError(w, err)
		return false
	}
	return true
}

// Drives lists mounted volumes separately from the folders authorized for browsing.
func (h *StorageHandler) Drives(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	drives, err := service.StorageDrives()
	if err != nil {
		writeError(w, "Couldn’t read mounted drives", model.ErrCodeInternalError, http.StatusInternalServerError)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, drives, http.StatusOK)
}

// Overview returns all authorized storage roots with live status, checked identity, and config conflicts.
func (h *StorageHandler) Overview(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	overview := h.mounts.Overview(r.Context(), nil)
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, overview, http.StatusOK)
}

// Rescan atomically rescans authorized roots and updates browse, search, jobs, and sharing together.
func (h *StorageHandler) Rescan(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	result := h.mounts.Rescan(r.Context())
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, result, http.StatusOK)
}

// Subfolders lazily lists subfolders under an authorized virtual path for the storage and folder pickers.
func (h *StorageHandler) Subfolders(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	path := r.URL.Query().Get("path")
	if path == "" {
		writeError(w, "path query parameter is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	entries, err := h.mounts.Subfolders(r.Context(), path)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"path": path, "entries": entries}, http.StatusOK)
}

// DiagnoseMissingDrive diagnoses why an expected drive or folder is missing and returns copyable config previews.
func (h *StorageHandler) DiagnoseMissingDrive(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	var req model.MissingDriveRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	diag := h.mounts.DiagnoseMissingDrive(req, nil)
	writeJSON(w, diag, http.StatusOK)
}

// AddMount adds a GUI-managed storage root persisted across restarts.
func (h *StorageHandler) AddMount(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	var req model.MountPoint
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	root, err := h.mounts.AddGUIMount(r.Context(), req)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"root": root}, http.StatusCreated)
}

// UpdateMount updates a GUI-managed storage root; YAML/env roots return ErrConfigLocked.
func (h *StorageHandler) UpdateMount(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	name := chi.URLParam(r, "name")
	var req struct {
		ReadOnly     bool   `json:"readOnly"`
		AutoDiscover bool   `json:"autoDiscover"`
		Kind         string `json:"kind"`
	}
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	root, err := h.mounts.UpdateGUIMount(r.Context(), name, req.ReadOnly, req.AutoDiscover, req.Kind)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"root": root}, http.StatusOK)
}

// RemoveMount deletes a GUI-managed storage root; YAML/env roots return ErrConfigLocked.
func (h *StorageHandler) RemoveMount(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	name := chi.URLParam(r, "name")
	if err := h.mounts.RemoveGUIMount(r.Context(), name); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// PreviewTrashPolicy previews how a proposed byte limit and retention period would affect Trash items on a mount.
func (h *StorageHandler) PreviewTrashPolicy(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	name := chi.URLParam(r, "name")
	var policy model.TrashPolicy
	if err := decodeJSONBody(w, r, &policy); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	preview := h.trash.PreviewPolicy(name, policy)
	writeJSON(w, preview, http.StatusOK)
}

// UpdateTrashPolicy saves and enforces a mount's bounded Trash byte limit and retention period.
func (h *StorageHandler) UpdateTrashPolicy(w http.ResponseWriter, r *http.Request) {
	if !h.requireOwner(w, r) {
		return
	}
	name := chi.URLParam(r, "name")
	var policy model.TrashPolicy
	if err := decodeJSONBody(w, r, &policy); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	saved, err := h.mounts.UpdateTrashPolicy(name, policy)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	if err := h.trash.EnforcePolicy(name, saved); err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"policy": saved}, http.StatusOK)
}
