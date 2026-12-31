package handler

import (
	"net/http"
	"strconv"

	"github.com/go-chi/chi/v5"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// CatalogHandler serves the owner's indexing and processing settings.
type CatalogHandler struct {
	catalog *service.CatalogService
}

func NewCatalogHandler(catalog *service.CatalogService) *CatalogHandler {
	return &CatalogHandler{catalog: catalog}
}

// RegisterRoutes mounts /api/v1/catalog.
func (h *CatalogHandler) RegisterRoutes(r chi.Router) {
	r.Get("/", h.Status)
	r.Post("/folders", h.AddFolder)
	r.Patch("/folders/{id}", h.UpdateFolder)
	r.Delete("/folders/{id}", h.RemoveFolder)
	r.Post("/rescan", h.Rescan)
	r.Post("/pause", h.Pause)
	r.Post("/exclusions", h.AddExclusion)
	r.Delete("/exclusions/{id}", h.RemoveExclusion)
	r.Post("/rebuild", h.Rebuild)
	r.Post("/forget", h.ForgetProcessed)
}

// RegisterProcessingRoutes mounts /api/v1/processing.
func (h *CatalogHandler) RegisterProcessingRoutes(r chi.Router) {
	r.Get("/", h.Processing)
	r.Put("/", h.SetProcessing)
	r.Post("/test", h.TestProcessing)
	r.Post("/pause", h.PauseProcessing)
}

func actor(r *http.Request) string { return authcontext.Username(r.Context()) }

func idParam(w http.ResponseWriter, r *http.Request) (int64, bool) {
	id, err := strconv.ParseInt(chi.URLParam(r, "id"), 10, 64)
	if err != nil || id <= 0 {
		writeError(w, "Invalid id", model.ErrCodeValidationError, http.StatusBadRequest)
		return 0, false
	}
	return id, true
}

func decode(w http.ResponseWriter, r *http.Request, into any) bool {
	if err := decodeJSONBody(w, r, into); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return false
	}
	return true
}

// Status lists indexed folders, exclusions and storage.
// GET /api/v1/catalog
func (h *CatalogHandler) Status(w http.ResponseWriter, r *http.Request) {
	status, err := h.catalog.Status(r.Context(), actor(r))
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, status, http.StatusOK)
}

type addFolderRequest struct {
	Path         string `json:"path"`
	ReadContents *bool  `json:"readContents,omitempty"`
}

// AddFolder starts indexing a folder.
// POST /api/v1/catalog/folders
func (h *CatalogHandler) AddFolder(w http.ResponseWriter, r *http.Request) {
	var req addFolderRequest
	if !decode(w, r, &req) {
		return
	}
	read := req.ReadContents == nil || *req.ReadContents
	folder, err := h.catalog.AddFolder(r.Context(), actor(r), req.Path, read)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, folder, http.StatusCreated)
}

type updateFolderRequest struct {
	ReadContents *bool               `json:"readContents,omitempty"`
	Consent      *[]catalog.DataKind `json:"consent,omitempty"`
}

// UpdateFolder changes how a folder is read and what it may send.
// PATCH /api/v1/catalog/folders/{id}
func (h *CatalogHandler) UpdateFolder(w http.ResponseWriter, r *http.Request) {
	id, ok := idParam(w, r)
	if !ok {
		return
	}
	var req updateFolderRequest
	if !decode(w, r, &req) {
		return
	}
	if err := h.catalog.UpdateFolder(r.Context(), actor(r), id, service.CatalogFolderPatch{ReadContents: req.ReadContents, Consent: req.Consent}); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// RemoveFolder stops indexing a folder and deletes its catalog data.
// DELETE /api/v1/catalog/folders/{id}
func (h *CatalogHandler) RemoveFolder(w http.ResponseWriter, r *http.Request) {
	id, ok := idParam(w, r)
	if !ok {
		return
	}
	if err := h.catalog.RemoveFolder(r.Context(), actor(r), id); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

type folderRequest struct {
	FolderID int64 `json:"folderId,omitempty"`
}

// Rescan reads one folder, or every folder, again.
// POST /api/v1/catalog/rescan
func (h *CatalogHandler) Rescan(w http.ResponseWriter, r *http.Request) {
	var req folderRequest
	if !decode(w, r, &req) {
		return
	}
	if err := h.catalog.Rescan(r.Context(), actor(r), req.FolderID); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusAccepted)
}

type pauseRequest struct {
	Paused bool `json:"paused"`
}

// Pause stops or resumes indexing.
// POST /api/v1/catalog/pause
func (h *CatalogHandler) Pause(w http.ResponseWriter, r *http.Request) {
	var req pauseRequest
	if !decode(w, r, &req) {
		return
	}
	if err := h.catalog.SetPaused(r.Context(), actor(r), req.Paused); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

type exclusionRequest struct {
	Kind  catalog.ExclusionKind `json:"kind"`
	Value string                `json:"value"`
}

// AddExclusion leaves a folder or a name pattern out of the catalog.
// POST /api/v1/catalog/exclusions
func (h *CatalogHandler) AddExclusion(w http.ResponseWriter, r *http.Request) {
	var req exclusionRequest
	if !decode(w, r, &req) {
		return
	}
	exclusion, err := h.catalog.AddExclusion(r.Context(), actor(r), req.Kind, req.Value)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, exclusion, http.StatusCreated)
}

// RemoveExclusion indexes what an exclusion left out.
// DELETE /api/v1/catalog/exclusions/{id}
func (h *CatalogHandler) RemoveExclusion(w http.ResponseWriter, r *http.Request) {
	id, ok := idParam(w, r)
	if !ok {
		return
	}
	if err := h.catalog.RemoveExclusion(r.Context(), actor(r), id); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// Rebuild deletes the catalog and indexes every folder again; settings stay.
// POST /api/v1/catalog/rebuild
func (h *CatalogHandler) Rebuild(w http.ResponseWriter, r *http.Request) {
	if err := h.catalog.Rebuild(r.Context(), actor(r)); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusAccepted)
}

// ForgetProcessed deletes what a processor made from one folder, or all.
// POST /api/v1/catalog/forget
func (h *CatalogHandler) ForgetProcessed(w http.ResponseWriter, r *http.Request) {
	var req folderRequest
	if !decode(w, r, &req) {
		return
	}
	if err := h.catalog.ForgetProcessed(r.Context(), actor(r), req.FolderID); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// Processing says who processes data, where it goes and what it cost.
// GET /api/v1/processing
func (h *CatalogHandler) Processing(w http.ResponseWriter, r *http.Request) {
	status, err := h.catalog.ProcessingStatus(r.Context(), actor(r))
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, status, http.StatusOK)
}

type processingRequest struct {
	Provider   catalog.Provider      `json:"provider"`
	Endpoint   string                `json:"endpoint,omitempty"`
	EmbedModel string                `json:"embedModel,omitempty"`
	ReadModel  string                `json:"readModel,omitempty"`
	Limit      model.ProcessingLimit `json:"limit"`
}

func (p processingRequest) input() service.ProcessingInput {
	return service.ProcessingInput{Provider: p.Provider, Endpoint: p.Endpoint, EmbedModel: p.EmbedModel, ReadModel: p.ReadModel, Limit: p.Limit}
}

// SetProcessing chooses the processor.
// PUT /api/v1/processing
func (h *CatalogHandler) SetProcessing(w http.ResponseWriter, r *http.Request) {
	var req processingRequest
	if !decode(w, r, &req) {
		return
	}
	if err := h.catalog.SetProcessing(r.Context(), actor(r), req.input()); err != nil {
		HandleServiceError(w, err)
		return
	}
	h.Processing(w, r)
}

// TestProcessing checks a processor's models without saving.
// POST /api/v1/processing/test
func (h *CatalogHandler) TestProcessing(w http.ResponseWriter, r *http.Request) {
	var req processingRequest
	if !decode(w, r, &req) {
		return
	}
	check, err := h.catalog.TestProcessing(r.Context(), actor(r), req.input())
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, check, http.StatusOK)
}

// PauseProcessing stops or resumes sending data.
// POST /api/v1/processing/pause
func (h *CatalogHandler) PauseProcessing(w http.ResponseWriter, r *http.Request) {
	var req pauseRequest
	if !decode(w, r, &req) {
		return
	}
	if err := h.catalog.SetProcessingPaused(r.Context(), actor(r), req.Paused); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}
