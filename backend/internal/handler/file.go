package handler

import (
	"encoding/json"
	"errors"
	"io"
	"io/fs"
	"net/http"
	"strings"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/middleware"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/validator"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// FileHandler handles file-related HTTP requests
type FileHandler struct {
	fileService service.FileManager
}

// NewFileHandler creates a new file handler
func NewFileHandler(fileService service.FileManager) *FileHandler {
	return &FileHandler{
		fileService: fileService,
	}
}

// RegisterRoutes registers file routes on the given router
func (h *FileHandler) RegisterRoutes(r chi.Router) {
	r.Use(h.routePeek)
	r.Get("/", h.ListRoots)
	r.Get("/stats", h.GetDriveStats)
	r.With(middleware.JSONCompression).Get("/list/*", h.ListPath)
	// A mount may take any name, so operations on a path are chosen by query rather than by a
	// fixed first segment, and Properties takes the root, which no item can be created in.
	r.Post("/", h.Properties)
	r.Get("/*", h.GetPath)
	r.Post("/*", h.CreateItem)
	r.Put("/*", h.Rename)
	r.Patch("/*", h.PatchFile)
	r.Delete("/*", h.Delete)
}

// RegisterEmptyDirectoryRoutes registers the nonrecursive move cleanup endpoint.
func (h *FileHandler) RegisterEmptyDirectoryRoutes(r chi.Router) {
	r.Delete("/*", h.removeEmptyDirectory)
}

func (h *FileHandler) removeEmptyDirectory(w http.ResponseWriter, r *http.Request) {
	if err := h.fileService.RemoveEmptyDirectory(r.Context(), chi.URLParam(r, "*")); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// ListPath returns a whole directory without the polymorphic file-info lookup.
func (h *FileHandler) ListPath(w http.ResponseWriter, r *http.Request) {
	path := chi.URLParam(r, "*")
	if path == "" {
		writeError(w, "Path is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	list, err := h.fileService.List(r.Context(), path)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, directoryListing(list), http.StatusOK)
}

// PeekResponse is a few entries of a directory, for its grid tile.
type PeekResponse struct {
	Items []model.FileInfo `json:"items"`
}

// routePeek uses the whole path below /files before list and stats routes match.
func (h *FileHandler) routePeek(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Method == http.MethodGet && r.URL.Query().Has("peek") {
			path := strings.TrimPrefix(chi.RouteContext(r.Context()).RoutePath, "/")
			h.peekPath(w, r, path)
			return
		}
		next.ServeHTTP(w, r)
	})
}

func (h *FileHandler) peekPath(w http.ResponseWriter, r *http.Request, path string) {
	if path == "" {
		writeError(w, "Path is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	items, err := h.fileService.Peek(r.Context(), path, r.URL.Query().Get("hidden") == "1")
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, PeekResponse{Items: items}, http.StatusOK)
}

// PropertiesRequest names the items Properties describes.
type PropertiesRequest struct {
	Paths       []string `json:"paths"`
	EntriesOnly bool     `json:"entriesOnly"`
}

// Properties returns owners, dates and totals for a selection.
// POST /api/v1/files
func (h *FileHandler) Properties(w http.ResponseWriter, r *http.Request) {
	var request PropertiesRequest
	if err := decodeJSONBody(w, r, &request); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if len(request.Paths) == 0 || len(request.Paths) > service.MaxPropertiesPaths {
		writeError(w, "Choose between 1 and 1000 items", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if request.EntriesOnly {
		h.entries(w, r, request.Paths)
		return
	}
	properties, err := h.fileService.Properties(r.Context(), request.Paths)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, properties, http.StatusOK)
}

// Return the surviving entries in request order without listing or walking folders.
func (h *FileHandler) entries(w http.ResponseWriter, r *http.Request, paths []string) {
	items := make([]model.FileInfo, 0, len(paths))
	for _, path := range paths {
		if r.Context().Err() != nil {
			return
		}
		item, err := h.fileService.EntryInfo(r.Context(), path)
		if errors.Is(err, service.ErrPathNotFound) {
			continue
		}
		if err != nil {
			HandleServiceError(w, err)
			return
		}
		items = append(items, *item)
	}
	writeJSON(w, map[string][]model.FileInfo{"items": items}, http.StatusOK)
}

// MountPointResponse represents a mount point in API responses
type MountPointResponse struct {
	Name     string `json:"name"`
	Path     string `json:"path"`
	ReadOnly bool   `json:"readOnly"`
	Kind     string `json:"kind"`
}

// RootsResponse represents the list of mount points
type RootsResponse struct {
	Roots []MountPointResponse `json:"roots"`
}

// CreateItemRequest represents the create file/directory/symlink request body.
// Target is the virtual path a symlink points to.
type CreateItemRequest struct {
	Name    string `json:"name"`
	Type    string `json:"type,omitempty"`
	Content string `json:"content,omitempty"`
	Target  string `json:"target,omitempty"`
}

// RenameRequest represents the rename request body
type RenameRequest struct {
	NewPath string `json:"newPath"`
}

// A missing field leaves value nil. An explicit null is invalid even when
// the other field carries a valid write.
type patchField[T string | uint32 | bool] struct {
	value *T
}

func (f *patchField[T]) UnmarshalJSON(data []byte) error {
	if err := json.Unmarshal(data, &f.value); err != nil {
		return err
	}
	if f.value == nil {
		return errors.New("patch field cannot be null")
	}
	return nil
}

// PatchFileRequest saves a file's content, changes an item's permission bits, or hides or
// shows it. The body holds exactly one of the three, so a body without content never empties
// a file.
type PatchFileRequest struct {
	Content patchField[string] `json:"content"`
	Mode    patchField[uint32] `json:"mode"`
	Hidden  patchField[bool]   `json:"hidden"`
}

func (r PatchFileRequest) fields() int {
	count := 0
	for _, set := range []bool{r.Content.value != nil, r.Mode.value != nil, r.Hidden.value != nil} {
		if set {
			count++
		}
	}
	return count
}

// ModeResponse is an item's permission bits after a change.
type ModeResponse struct {
	Mode uint32 `json:"mode"`
}

// ListRoots returns all configured mount points (filtered by per-user grants for non-owners)
// GET /api/v1/files
func (h *FileHandler) ListRoots(w http.ResponseWriter, r *http.Request) {
	mounts := h.fileService.ListMountPointsForUser(r.Context())

	roots := make([]MountPointResponse, len(mounts))
	for i, mount := range mounts {
		roots[i] = MountPointResponse{
			Name:     mount.Name,
			Path:     mount.Path,
			ReadOnly: mount.ReadOnly,
			Kind:     mount.Kind,
		}
	}

	writeJSON(w, RootsResponse{Roots: roots}, http.StatusOK)
}

// GetDriveStats returns disk usage statistics for all mount points
// GET /api/v1/files/stats
func (h *FileHandler) GetDriveStats(w http.ResponseWriter, r *http.Request) {
	stats, err := h.fileService.GetDriveStats(r.Context())
	if err != nil {
		HandleServiceError(w, err)
		return
	}

	writeJSON(w, stats, http.StatusOK)
}

// GetPath handles GET requests for a path - returns directory listing or file info
// GET /api/v1/files/*path
func (h *FileHandler) GetPath(w http.ResponseWriter, r *http.Request) {
	path := chi.URLParam(r, "*")
	if path == "" {
		h.ListRoots(w, r)
		return
	}

	// Check if this is a directory or file
	info, err := h.fileService.GetInfo(r.Context(), path)
	if err != nil {
		HandleServiceError(w, err)
		return
	}

	if info.IsDir {
		// Return directory listing
		list, err := h.fileService.List(r.Context(), path)
		if err != nil {
			HandleServiceError(w, err)
			return
		}
		writeJSON(w, list, http.StatusOK)
	} else {
		// Return file info
		writeJSON(w, info, http.StatusOK)
	}
}

// CreateItem creates a new directory, file or symlink
// POST /api/v1/files/*path
func (h *FileHandler) CreateItem(w http.ResponseWriter, r *http.Request) {
	basePath := chi.URLParam(r, "*")

	var req CreateItemRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	itemType := req.Type
	if itemType == "" {
		itemType = "directory"
	}

	if req.Name == "" {
		writeError(w, "Name is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	if !validator.IsValidFileName(req.Name) {
		writeError(w, "Name cannot contain path separators or special path names", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	// Build full path
	fullPath := basePath
	if fullPath != "" {
		fullPath = fullPath + "/" + req.Name
	} else {
		fullPath = req.Name
	}

	if (itemType == "symlink") != (req.Target != "") {
		writeError(w, "A symlink needs a target, and only a symlink takes one", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	switch itemType {
	case "symlink":
		// The server may number the name, so the reply names the link it made.
		info, err := h.fileService.CreateLink(r.Context(), basePath, req.Name, req.Target)
		if err != nil {
			HandleServiceError(w, err)
			return
		}
		writeJSON(w, info, http.StatusCreated)
		return
	case "directory", "folder":
		// Create directory
		if err := h.fileService.CreateDir(r.Context(), fullPath); err != nil {
			HandleServiceError(w, err)
			return
		}
	case "file":
		// Create file without overwriting any existing item
		file, err := h.fileService.CreateFile(r.Context(), fullPath)
		if err != nil {
			HandleServiceError(w, err)
			return
		}

		if req.Content != "" {
			if _, err := io.WriteString(file, req.Content); err != nil {
				_ = file.Close()
				_ = h.fileService.Delete(r.Context(), fullPath)
				writeError(w, "Failed to write file content", model.ErrCodeInternalError, http.StatusInternalServerError)
				return
			}
		}

		if err := file.Close(); err != nil {
			_ = h.fileService.Delete(r.Context(), fullPath)
			writeError(w, "Failed to create file", model.ErrCodeInternalError, http.StatusInternalServerError)
			return
		}
	default:
		writeError(w, "Type must be file, directory or symlink", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	// Return the created item info
	info, err := h.fileService.GetInfo(r.Context(), fullPath)
	if err != nil {
		HandleServiceError(w, err)
		return
	}

	writeJSON(w, info, http.StatusCreated)
}

// PatchFile overwrites an existing file's content, changes an item's mode, or hides or shows it
// PATCH /api/v1/files/*path
func (h *FileHandler) PatchFile(w http.ResponseWriter, r *http.Request) {
	path := chi.URLParam(r, "*")
	if path == "" {
		writeError(w, "Path is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	var req PatchFileRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if req.fields() != 1 {
		writeError(w, "Send one of content, mode or hidden", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if req.Mode.value != nil {
		h.setMode(w, r, path, *req.Mode.value)
		return
	}
	if req.Hidden.value != nil {
		info, err := h.fileService.SetHidden(r.Context(), path, *req.Hidden.value)
		if err != nil {
			HandleServiceError(w, err)
			return
		}
		writeJSON(w, info, http.StatusOK)
		return
	}

	if err := h.fileService.WriteFile(r.Context(), path, []byte(*req.Content.value)); err != nil {
		HandleServiceError(w, err)
		return
	}

	info, err := h.fileService.GetInfo(r.Context(), path)
	if err != nil {
		HandleServiceError(w, err)
		return
	}

	writeJSON(w, info, http.StatusOK)
}

// setMode accepts the permission bits alone: set-id and sticky bits stay as the item has them.
func (h *FileHandler) setMode(w http.ResponseWriter, r *http.Request, path string, mode uint32) {
	if mode > 0o777 {
		writeError(w, "Mode must be between 0 and 0o777 (511)", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	changed, err := h.fileService.SetMode(r.Context(), path, fs.FileMode(mode))
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, ModeResponse{Mode: uint32(changed)}, http.StatusOK)
}

// Rename renames/moves a file or directory
// PUT /api/v1/files/*path
func (h *FileHandler) Rename(w http.ResponseWriter, r *http.Request) {
	oldPath := chi.URLParam(r, "*")
	if oldPath == "" {
		writeError(w, "Path is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	var req RenameRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	// Validate new path
	if req.NewPath == "" {
		writeError(w, "New path is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	// Perform rename
	if err := h.fileService.Rename(r.Context(), oldPath, req.NewPath); err != nil {
		HandleServiceError(w, err)
		return
	}

	// Return the renamed file/directory info
	info, err := h.fileService.GetInfo(r.Context(), req.NewPath)
	if err != nil {
		HandleServiceError(w, err)
		return
	}

	writeJSON(w, info, http.StatusOK)
}

// Delete removes a file or directory
// DELETE /api/v1/files/*path
func (h *FileHandler) Delete(w http.ResponseWriter, r *http.Request) {
	path := chi.URLParam(r, "*")
	if path == "" {
		writeError(w, "Path is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	// Check if confirmation is required (query param)
	confirm := r.URL.Query().Get("confirm")
	if confirm != "true" {
		// Check if path exists and get info; deleting a symlink removes only the link
		info, err := h.fileService.EntryInfo(r.Context(), path)
		if err != nil {
			HandleServiceError(w, err)
			return
		}

		// If it's a directory, require confirmation
		if info.IsDir {
			writeError(w, "Confirmation required to delete directory. Add ?confirm=true to confirm.", model.ErrCodeValidationError, http.StatusBadRequest)
			return
		}
	}

	// Perform delete
	if err := h.fileService.Delete(r.Context(), path); err != nil {
		HandleServiceError(w, err)
		return
	}

	writeJSON(w, map[string]string{"message": "Deleted successfully"}, http.StatusOK)
}
