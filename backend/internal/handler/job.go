package handler

import (
	"net/http"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// JobHandler handles job-related HTTP requests
type JobHandler struct {
	jobService service.JobService
}

// NewJobHandler creates a new job handler
func NewJobHandler(jobService service.JobService) *JobHandler {
	return &JobHandler{
		jobService: jobService,
	}
}

// RegisterRoutes registers job routes on the given router
func (h *JobHandler) RegisterRoutes(r chi.Router) {
	r.Get("/", h.List)
	r.Post("/", h.Create)
	r.Get("/events", h.Events)
	r.Get("/{id}", h.Get)
	r.Delete("/{id}", h.Cancel)
	r.Post("/{id}/answer", h.Answer)
}

// CreateJobRequest represents the create job request body. A compress job
// takes sourcePaths instead of sourcePath, and destPath is the archive's folder.
type CreateJobRequest struct {
	Type        string   `json:"type"`
	SourcePath  string   `json:"sourcePath"`
	SourcePaths []string `json:"sourcePaths,omitempty"`
	DestPath    string   `json:"destPath,omitempty"`
	// Ask makes a copy or move wait for answers instead of failing.
	Ask bool `json:"ask,omitempty"`
	// Mode is the permission bits a chmod job applies, 0 to 0o777.
	Mode *uint32 `json:"mode,omitempty"`
}

// AnswerJobRequest answers the question a waiting job asks.
type AnswerJobRequest struct {
	QuestionID  string `json:"questionId"`
	Answer      string `json:"answer"`
	ApplyToRest bool   `json:"applyToRest,omitempty"`
}

// JobListResponse represents the list of jobs
type JobListResponse struct {
	Jobs []*model.Job `json:"jobs"`
}

// List returns all jobs
// GET /api/v1/jobs
func (h *JobHandler) List(w http.ResponseWriter, r *http.Request) {
	jobs, err := h.jobService.List(r.Context())
	if err != nil {
		writeError(w, "Failed to list jobs", model.ErrCodeInternalError, http.StatusInternalServerError)
		return
	}

	if jobs == nil {
		jobs = []*model.Job{}
	}
	response := JobListResponse{Jobs: jobs}

	writeJSON(w, response, http.StatusOK)
}

// Get returns a job by ID
// GET /api/v1/jobs/:id
func (h *JobHandler) Get(w http.ResponseWriter, r *http.Request) {
	jobID := chi.URLParam(r, "id")
	if jobID == "" {
		writeError(w, "Job ID is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	job, err := h.jobService.Get(r.Context(), jobID)
	if err != nil {
		HandleServiceError(w, err)
		return
	}

	writeJSON(w, job, http.StatusOK)
}

// Create creates a new job
// POST /api/v1/jobs
func (h *JobHandler) Create(w http.ResponseWriter, r *http.Request) {
	var req CreateJobRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	// Validate job type
	jobType := model.JobType(req.Type)
	if !jobType.IsValid() {
		writeError(w, "Invalid job type. Must be 'copy', 'move', 'delete', 'chmod' or 'compress'", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	if jobType == model.JobTypeCompress {
		if len(req.SourcePaths) == 0 || req.SourcePath != "" {
			writeError(w, "Compress takes sourcePaths instead of sourcePath", model.ErrCodeValidationError, http.StatusBadRequest)
			return
		}
	} else {
		if len(req.SourcePaths) > 0 {
			writeError(w, "Only compress takes sourcePaths", model.ErrCodeValidationError, http.StatusBadRequest)
			return
		}
		if req.SourcePath == "" {
			writeError(w, "Source path is required", model.ErrCodeValidationError, http.StatusBadRequest)
			return
		}
	}

	// Validate destination path for copy and move
	if (jobType == model.JobTypeCopy || jobType == model.JobTypeMove) && req.DestPath == "" {
		writeError(w, "Destination path is required for copy and move operations", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if req.Ask && jobType != model.JobTypeCopy && jobType != model.JobTypeMove {
		writeError(w, "Only copy and move jobs can ask", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	if (jobType == model.JobTypeChmod) != (req.Mode != nil) {
		writeError(w, "A mode is required for chmod and allowed for nothing else", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if req.Mode != nil && (*req.Mode > 0o777 || req.DestPath != "") {
		writeError(w, "Chmod takes a mode between 0 and 0o777 (511) and no destination", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	// Create job params
	params := model.JobParams{
		Type:        jobType,
		SourcePath:  req.SourcePath,
		SourcePaths: req.SourcePaths,
		DestPath:    req.DestPath,
		Ask:         req.Ask,
		Mode:        req.Mode,
	}

	// Create job
	job, err := h.jobService.Create(r.Context(), params)
	if err != nil {
		HandleServiceError(w, err)
		return
	}

	writeJSON(w, job, http.StatusAccepted)
}

// Cancel cancels a running job
// DELETE /api/v1/jobs/:id
func (h *JobHandler) Cancel(w http.ResponseWriter, r *http.Request) {
	jobID := chi.URLParam(r, "id")
	if jobID == "" {
		writeError(w, "Job ID is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}

	if err := h.jobService.Cancel(r.Context(), jobID); err != nil {
		HandleServiceError(w, err)
		return
	}

	writeJSON(w, map[string]string{"message": "Job cancelled successfully"}, http.StatusOK)
}

// Answer replies to the question a waiting job asks and returns the job.
// POST /api/v1/jobs/:id/answer
func (h *JobHandler) Answer(w http.ResponseWriter, r *http.Request) {
	var req AnswerJobRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	answer, ok := model.ParseJobAnswer(req.Answer)
	if !ok || req.QuestionID == "" {
		writeError(w, "Answer must be skip, rename, replace, merge, retry or continue, with the question ID", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	job, err := h.jobService.Answer(r.Context(), chi.URLParam(r, "id"), model.JobAnswerParams{
		QuestionID:  req.QuestionID,
		Answer:      answer,
		ApplyToRest: req.ApplyToRest,
	})
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, job, http.StatusOK)
}
