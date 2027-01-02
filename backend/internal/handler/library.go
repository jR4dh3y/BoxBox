package handler

import (
	"errors"
	"net/http"
	"strconv"

	"github.com/go-chi/chi/v5"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/middleware"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// LibraryHandler serves the gallery, smart folders and collections for one
// filesystem view, so every item is checked as the signed-in person.
type LibraryHandler struct {
	catalog *service.CatalogService
	fs      filesystem.FS
}

func NewLibraryHandler(catalog *service.CatalogService, fsys filesystem.FS) *LibraryHandler {
	return &LibraryHandler{catalog: catalog, fs: fsys}
}

// RegisterRoutes mounts /api/v1/library.
func (h *LibraryHandler) RegisterRoutes(r chi.Router) {
	r.Get("/folders", h.Folders)
	r.With(middleware.JSONCompression).Post("/query", h.Query)
	r.Post("/timeline", h.Timeline)
}

// Folders lists the indexed folders the signed-in person can see.
// GET /api/v1/library/folders
func (h *LibraryHandler) Folders(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, map[string]any{"folders": h.catalog.LibraryFolders(h.fs, actor(r))}, http.StatusOK)
}

// RegisterSmartFolderRoutes mounts /api/v1/smart-folders.
func (h *LibraryHandler) RegisterSmartFolderRoutes(r chi.Router) {
	r.Get("/", h.SmartFolders)
	r.Post("/", h.CreateSmartFolder)
	r.Patch("/{id}", h.UpdateSmartFolder)
	r.Delete("/{id}", h.DeleteSmartFolder)
	r.With(middleware.JSONCompression).Get("/{id}/items", h.SmartFolderItems)
}

// RegisterCollectionRoutes mounts /api/v1/collections.
func (h *LibraryHandler) RegisterCollectionRoutes(r chi.Router) {
	r.Get("/", h.Collections)
	r.Post("/", h.CreateCollection)
	r.Patch("/{id}", h.RenameCollection)
	r.Delete("/{id}", h.DeleteCollection)
	r.With(middleware.JSONCompression).Get("/{id}/items", h.CollectionItems)
	r.Post("/{id}/items", h.AddToCollection)
	r.Post("/{id}/items/remove", h.RemoveFromCollection)
}

type queryRequest struct {
	Query  catalog.Query `json:"query"`
	Cursor string        `json:"cursor,omitempty"`
	Limit  int           `json:"limit,omitempty"`
}

// CatalogPageResponse is one page of items and the cursor for the next.
type CatalogPageResponse struct {
	Items []model.CatalogItem `json:"items"`
	Next  string              `json:"next,omitempty"`
}

// Query lists cataloged files matching a filter.
// POST /api/v1/library/query
func (h *LibraryHandler) Query(w http.ResponseWriter, r *http.Request) {
	var req queryRequest
	if !decode(w, r, &req) {
		return
	}
	if req.Limit == 0 {
		req.Limit = 200
	}
	page, err := h.catalog.Query(r.Context(), h.fs, actor(r), req.Query, req.Cursor, req.Limit)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, CatalogPageResponse{Items: page.Items, Next: page.Next}, http.StatusOK)
}

type timelineMonth struct {
	Month string `json:"month"`
	Count int    `json:"count"`
}

// Timeline counts matching files per month.
// POST /api/v1/library/timeline
func (h *LibraryHandler) Timeline(w http.ResponseWriter, r *http.Request) {
	var req queryRequest
	if !decode(w, r, &req) {
		return
	}
	months, err := h.catalog.Timeline(r.Context(), h.fs, actor(r), req.Query)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	out := make([]timelineMonth, len(months))
	for i, m := range months {
		out[i] = timelineMonth{Month: m.Month, Count: m.Count}
	}
	writeJSON(w, map[string]any{"months": out}, http.StatusOK)
}

func (h *LibraryHandler) SmartFolders(w http.ResponseWriter, r *http.Request) {
	list, err := h.catalog.SmartFolders(r.Context(), h.fs, actor(r))
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"smartFolders": list}, http.StatusOK)
}

type smartFolderRequest struct {
	Name  *string        `json:"name,omitempty"`
	Query *catalog.Query `json:"query,omitempty"`
}

func (h *LibraryHandler) CreateSmartFolder(w http.ResponseWriter, r *http.Request) {
	var req smartFolderRequest
	if !decode(w, r, &req) {
		return
	}
	if req.Name == nil || req.Query == nil {
		writeError(w, "A name and a query are required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	folder, err := h.catalog.CreateSmartFolder(r.Context(), h.fs, actor(r), *req.Name, *req.Query)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, folder, http.StatusCreated)
}

func (h *LibraryHandler) UpdateSmartFolder(w http.ResponseWriter, r *http.Request) {
	var req smartFolderRequest
	if !decode(w, r, &req) {
		return
	}
	folder, err := h.catalog.UpdateSmartFolder(r.Context(), h.fs, actor(r), chi.URLParam(r, "id"), req.Name, req.Query)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, folder, http.StatusOK)
}

func (h *LibraryHandler) DeleteSmartFolder(w http.ResponseWriter, r *http.Request) {
	if err := h.catalog.DeleteSmartFolder(r.Context(), actor(r), chi.URLParam(r, "id")); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

type smartFolderItemsResponse struct {
	SmartFolder model.SmartFolder   `json:"smartFolder"`
	Items       []model.CatalogItem `json:"items"`
	Next        string              `json:"next,omitempty"`
}

// SmartFolderItems lists what a smart folder holds now.
// GET /api/v1/smart-folders/{id}/items?cursor=&limit=
func (h *LibraryHandler) SmartFolderItems(w http.ResponseWriter, r *http.Request) {
	limit, _ := strconv.Atoi(r.URL.Query().Get("limit"))
	if limit == 0 {
		limit = 200
	}
	folder, page, err := h.catalog.SmartFolderItems(r.Context(), h.fs, actor(r), chi.URLParam(r, "id"), r.URL.Query().Get("cursor"), limit)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, smartFolderItemsResponse{SmartFolder: folder, Items: page.Items, Next: page.Next}, http.StatusOK)
}

func (h *LibraryHandler) Collections(w http.ResponseWriter, r *http.Request) {
	list, err := h.catalog.Collections(r.Context(), h.fs, actor(r))
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"collections": list}, http.StatusOK)
}

type collectionRequest struct {
	Name  string   `json:"name"`
	Paths []string `json:"paths,omitempty"`
}

func (h *LibraryHandler) CreateCollection(w http.ResponseWriter, r *http.Request) {
	var req collectionRequest
	if !decode(w, r, &req) {
		return
	}
	created, err := h.catalog.CreateCollection(r.Context(), h.fs, actor(r), req.Name, req.Paths)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, created, http.StatusCreated)
}

func (h *LibraryHandler) RenameCollection(w http.ResponseWriter, r *http.Request) {
	var req collectionRequest
	if !decode(w, r, &req) {
		return
	}
	if err := h.catalog.RenameCollection(r.Context(), actor(r), chi.URLParam(r, "id"), req.Name); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (h *LibraryHandler) DeleteCollection(w http.ResponseWriter, r *http.Request) {
	if err := h.catalog.DeleteCollection(r.Context(), actor(r), chi.URLParam(r, "id")); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

type collectionItemsResponse struct {
	Collection model.Collection    `json:"collection"`
	Items      []model.CatalogItem `json:"items"`
	// Missing are items that are gone or that you can no longer open.
	Missing []string `json:"missing"`
}

// CollectionItems lists a collection's files.
// GET /api/v1/collections/{id}/items
func (h *LibraryHandler) CollectionItems(w http.ResponseWriter, r *http.Request) {
	meta, items, missing, err := h.catalog.CollectionItems(r.Context(), h.fs, actor(r), chi.URLParam(r, "id"))
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, collectionItemsResponse{Collection: meta, Items: items, Missing: missing}, http.StatusOK)
}

type pathsRequest struct {
	Paths []string `json:"paths"`
}

func (h *LibraryHandler) AddToCollection(w http.ResponseWriter, r *http.Request) {
	var req pathsRequest
	if !decode(w, r, &req) {
		return
	}
	added, err := h.catalog.AddToCollection(r.Context(), h.fs, actor(r), chi.URLParam(r, "id"), req.Paths)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]int{"added": added}, http.StatusOK)
}

func (h *LibraryHandler) RemoveFromCollection(w http.ResponseWriter, r *http.Request) {
	var req pathsRequest
	if !decode(w, r, &req) {
		return
	}
	removed, err := h.catalog.RemoveFromCollection(r.Context(), actor(r), chi.URLParam(r, "id"), req.Paths)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]int{"removed": removed}, http.StatusOK)
}

// RenameHandler serves bulk rename and the extension check.
type RenameHandler struct {
	files service.FileService
}

func NewRenameHandler(files service.FileService) *RenameHandler {
	return &RenameHandler{files: files}
}

func (h *RenameHandler) RegisterRoutes(r chi.Router) {
	r.Post("/", h.Rename)
}

func (h *RenameHandler) RegisterContentRoutes(r chi.Router) {
	r.Post("/", h.ContentTypes)
}

type batchRenameRequest struct {
	Items []service.BatchRename `json:"items"`
	// DryRun checks every item and renames nothing.
	DryRun bool `json:"dryRun,omitempty"`
}

type batchRenameResponse struct {
	Items   []service.BatchRenameResult `json:"items"`
	Renamed int                         `json:"renamed"`
}

// Rename renames every item or none, and says why an item cannot be renamed.
// POST /api/v1/rename
func (h *RenameHandler) Rename(w http.ResponseWriter, r *http.Request) {
	var req batchRenameRequest
	if !decode(w, r, &req) {
		return
	}
	results, err := h.files.RenameBatch(r.Context(), req.Items, !req.DryRun)
	if errors.Is(err, service.ErrBatchRenameBlocked) {
		writeJSON(w, batchRenameResponse{Items: results}, http.StatusConflict)
		return
	}
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	renamed := 0
	for _, item := range results {
		if item.Status == service.RenameDone {
			renamed++
		}
	}
	writeJSON(w, batchRenameResponse{Items: results, Renamed: renamed}, http.StatusOK)
}

// ContentTypes reports each file's real type.
// POST /api/v1/content-types
func (h *RenameHandler) ContentTypes(w http.ResponseWriter, r *http.Request) {
	var req pathsRequest
	if !decode(w, r, &req) {
		return
	}
	checks, err := h.files.ContentTypes(r.Context(), req.Paths)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"items": checks}, http.StatusOK)
}
