package handler

import (
	"net/http"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/middleware"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// SearchHandler handles search-related HTTP requests
type SearchHandler struct {
	searchService service.SearchService
}

// NewSearchHandler creates a new search handler
func NewSearchHandler(searchService service.SearchService) *SearchHandler {
	return &SearchHandler{
		searchService: searchService,
	}
}

// RegisterRoutes registers search routes on the given router
func (h *SearchHandler) RegisterRoutes(r chi.Router) {
	r.With(middleware.JSONCompression).Get("/", h.Search)
}

// SearchResponse represents the search results response
type SearchResponse struct {
	Path    string               `json:"path"`
	Query   string               `json:"query"`
	Results []model.SearchResult `json:"results"`
	Count   int                  `json:"count"`
	// Coverage says whether the catalog answered for the whole folder.
	Coverage model.SearchCoverage `json:"coverage"`
	// Indexing lists indexed folders inside the search that are still being scanned.
	Indexing []string           `json:"indexing"`
	Meaning  model.MeaningState `json:"meaning"`
}

// Search handles search requests
// GET /api/v1/search?path=&q=
func (h *SearchHandler) Search(w http.ResponseWriter, r *http.Request) {
	path := r.URL.Query().Get("path")
	query := r.URL.Query().Get("q")
	if query == "" {
		writeError(w, "Search query is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if path == "" {
		writeError(w, "Search path is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	outcome, err := h.searchService.Find(r.Context(), path, query)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, SearchResponse{
		Path:     path,
		Query:    query,
		Results:  outcome.Results,
		Count:    len(outcome.Results),
		Coverage: outcome.Coverage,
		Indexing: outcome.Indexing,
		Meaning:  outcome.Meaning,
	}, http.StatusOK)
}
