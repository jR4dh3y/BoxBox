package handler

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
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
