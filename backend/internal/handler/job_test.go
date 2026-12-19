package handler

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

type stubJobService struct {
	service.JobService
	jobs []*model.Job
}

func (s stubJobService) List(context.Context) ([]*model.Job, error) { return s.jobs, nil }

func (s stubJobService) Get(_ context.Context, id string) (*model.Job, error) {
	for _, job := range s.jobs {
		if job.ID == id {
			return job, nil
		}
	}
	return nil, service.ErrJobNotFound
}

func serveJobs(t *testing.T, jobs []*model.Job, path string) *httptest.ResponseRecorder {
	t.Helper()
	router := chi.NewRouter()
	router.Route("/api/v1/jobs", NewJobHandler(stubJobService{jobs: jobs}).RegisterRoutes)
	rec := httptest.NewRecorder()
	router.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, path, nil))
	return rec
}

func TestListJobsReturnsEmptyArrayWhenThereAreNoJobs(t *testing.T) {
	rec := serveJobs(t, nil, "/api/v1/jobs")
	if got := strings.TrimSpace(rec.Body.String()); got != `{"jobs":[]}` {
		t.Fatalf("body = %s, want {\"jobs\":[]}", got)
	}
}

func TestGetJobHidesInternalFieldsAndKeepsTimesParseable(t *testing.T) {
	created := time.Date(2026, 10, 1, 7, 35, 37, 123456789, time.UTC)
	job := &model.Job{
		ID:                 "job-1",
		Owner:              "alice",
		Type:               model.JobTypeCopy,
		State:              model.JobStateRunning,
		SourcePath:         "media/a.txt",
		DestPath:           "media/b.txt",
		ResolvedSourcePath: "/srv/media/a.txt",
		ResolvedDestPath:   "/srv/media/b.txt",
		ResolvedSourceRoot: "/srv/media",
		ResolvedDestRoot:   "/srv/media",
		CreatedAt:          created,
	}
	rec := serveJobs(t, []*model.Job{job}, "/api/v1/jobs/job-1")

	body := rec.Body.String()
	for _, leaked := range []string{"alice", "/srv/media", "owner", "resolved"} {
		if strings.Contains(strings.ToLower(body), strings.ToLower(leaked)) {
			t.Fatalf("response leaks %q: %s", leaked, body)
		}
	}

	var fields map[string]any
	if err := json.Unmarshal(rec.Body.Bytes(), &fields); err != nil {
		t.Fatal(err)
	}
	if _, ok := fields["startedAt"]; ok {
		t.Fatalf("zero startedAt should be omitted: %s", body)
	}
	parsed, err := time.Parse(time.RFC3339Nano, fields["createdAt"].(string))
	if err != nil || !parsed.Equal(created) {
		t.Fatalf("createdAt = %v (%v), want %v", fields["createdAt"], err, created)
	}
}

type answeringJobService struct {
	stubJobService
	answered *model.JobAnswerParams
}

func (s answeringJobService) Answer(_ context.Context, id string, params model.JobAnswerParams) (*model.Job, error) {
	switch params.QuestionID {
	case "stale":
		return nil, service.ErrNoSuchQuestion
	case "misfit":
		return nil, service.ErrInvalidJobAnswer
	}
	*s.answered = params
	return &model.Job{ID: id, Type: model.JobTypeCopy, State: model.JobStateRunning}, nil
}

func TestWaitingJobShowsItsQuestionAndTakesAnswers(t *testing.T) {
	waiting := &model.Job{ID: "job-1", Type: model.JobTypeCopy, State: model.JobStateWaiting, Revision: 7, Question: &model.JobQuestion{
		ID: "q1",
		Body: model.ConflictQuestion{Name: "a.txt", Parent: "media", RenameTo: "a (copy 1).txt", CanReplace: true,
			Existing: model.EntrySide{Size: 3, Modified: time.Date(2026, 1, 2, 3, 4, 5, 0, time.UTC)}},
	}}
	var answered model.JobAnswerParams
	router := chi.NewRouter()
	router.Route("/api/v1/jobs", NewJobHandler(answeringJobService{stubJobService{jobs: []*model.Job{waiting}}, &answered}).RegisterRoutes)
	serve := func(method, path, body string) *httptest.ResponseRecorder {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, httptest.NewRequest(method, path, strings.NewReader(body)))
		return rec
	}

	got := serve(http.MethodGet, "/api/v1/jobs/job-1", "")
	want := `"question":{"id":"q1","kind":"conflict","name":"a.txt","parent":"media","existing":{"isDir":false,"size":3,"modified":"2026-01-02T03:04:05Z"},"incoming":{"isDir":false,"size":0,"modified":"0001-01-01T00:00:00Z"},"renameTo":"a (copy 1).txt","canMerge":false,"canReplace":true}`
	if !strings.Contains(got.Body.String(), want) || !strings.Contains(got.Body.String(), `"state":"waiting"`) || !strings.Contains(got.Body.String(), `"revision":7`) {
		t.Fatalf("waiting job = %s", got.Body.String())
	}

	for _, tt := range []struct {
		body   string
		status int
	}{
		{`{"questionId":"q1","answer":"rename","applyToRest":true}`, http.StatusOK},
		{`{"questionId":"stale","answer":"skip"}`, http.StatusConflict},
		{`{"questionId":"misfit","answer":"merge"}`, http.StatusBadRequest},
		{`{"questionId":"q1","answer":"overwrite"}`, http.StatusBadRequest},
		{`{"answer":"skip"}`, http.StatusBadRequest},
	} {
		if rec := serve(http.MethodPost, "/api/v1/jobs/job-1/answer", tt.body); rec.Code != tt.status {
			t.Fatalf("%s: status %d, want %d: %s", tt.body, rec.Code, tt.status, rec.Body.String())
		}
	}
	if answered != (model.JobAnswerParams{QuestionID: "q1", Answer: model.AnswerRename, ApplyToRest: true}) {
		t.Fatalf("service got %+v", answered)
	}
}

func TestCreateJobTakesSourcePathsOnlyForCompress(t *testing.T) {
	home := t.TempDir()
	for _, name := range []string{"a.txt", "b.txt"} {
		if err := os.WriteFile(filepath.Join(home, name), nil, 0o644); err != nil {
			t.Fatal(err)
		}
	}
	jobs := service.NewJobService(filesystem.NewOsFS(), nil, service.JobServiceConfig{
		MountPoints: []model.MountPoint{{Name: "home", Path: home}},
	})
	router := chi.NewRouter()
	router.Route("/api/v1/jobs", NewJobHandler(jobs).RegisterRoutes)
	post := func(body string) *httptest.ResponseRecorder {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, httptest.NewRequest(http.MethodPost, "/api/v1/jobs", strings.NewReader(body)))
		return rec
	}
	tooMany := `"home/a.txt"` + strings.Repeat(`,"home/a.txt"`, service.MaxPropertiesPaths)

	for _, c := range []struct {
		body string
		want int
	}{
		{`{"type":"compress","sourcePath":"home/a.txt"}`, http.StatusBadRequest},
		{`{"type":"compress","sourcePaths":[]}`, http.StatusBadRequest},
		{`{"type":"compress","sourcePath":"home/a.txt","sourcePaths":["home/b.txt"]}`, http.StatusBadRequest},
		{`{"type":"copy","sourcePaths":["home/a.txt"],"destPath":"home/c.txt"}`, http.StatusBadRequest},
		{`{"type":"delete","sourcePath":"home/a.txt","sourcePaths":["home/b.txt"]}`, http.StatusBadRequest},
		{`{"type":"compress","sourcePaths":[` + tooMany + `]}`, http.StatusBadRequest},
		{`{"type":"compress","sourcePaths":["home/missing.txt"]}`, http.StatusNotFound},
	} {
		if rec := post(c.body); rec.Code != c.want {
			t.Errorf("POST %.80s: status = %d, want %d: %s", c.body, rec.Code, c.want, rec.Body.String())
		}
	}

	rec := post(`{"type":"compress","sourcePaths":["home/a.txt","home/b.txt"],"destPath":"home"}`)
	if rec.Code != http.StatusAccepted {
		t.Fatalf("compress: status = %d: %s", rec.Code, rec.Body.String())
	}
	var job struct {
		SourcePath  string   `json:"sourcePath"`
		SourcePaths []string `json:"sourcePaths"`
		DestPath    string   `json:"destPath"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &job); err != nil {
		t.Fatal(err)
	}
	if job.SourcePath != "home/a.txt" || len(job.SourcePaths) != 2 || job.DestPath != "home/Archive.zip" {
		t.Fatalf("compress job = %+v", job)
	}
}

// Each job type takes only its own parameters: ask for copy and move, mode for chmod, sourcePaths for compress.
func TestCreateJobRefusesAnotherTypesParams(t *testing.T) {
	router := chi.NewRouter()
	router.Route("/api/v1/jobs", NewJobHandler(stubJobService{}).RegisterRoutes)
	for _, body := range []string{
		`{"type":"delete","sourcePath":"home/a.txt","ask":true}`,
		`{"type":"chmod","sourcePath":"home","mode":420,"ask":true}`,
		`{"type":"compress","sourcePaths":["home/a.txt"],"ask":true}`,
		`{"type":"compress","sourcePaths":["home/a.txt"],"mode":420}`,
		`{"type":"chmod","sourcePaths":["home"],"mode":420}`,
	} {
		rec := httptest.NewRecorder()
		router.ServeHTTP(rec, httptest.NewRequest(http.MethodPost, "/api/v1/jobs", strings.NewReader(body)))
		if rec.Code != http.StatusBadRequest {
			t.Errorf("POST %s: status = %d, want 400: %s", body, rec.Code, rec.Body.String())
		}
	}
}
