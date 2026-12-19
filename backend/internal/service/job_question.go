package service

import (
	"context"
	"errors"
	"time"
	"uuid"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

var (
	// errNoAnswer fails a job whose question waited answerTimeout.
	errNoAnswer = errors.New("No answer")
	errStopping = errors.New("the server stopped while the job waited")
)

// ask publishes a question, waits for its answer without holding a job lock
// or a running slot, and returns the answer, which Answer has already checked
// against it.
func (s *jobService) ask(ctx context.Context, job *model.Job, run *runningJob, body model.QuestionBody) (model.JobAnswerParams, error) {
	question := &model.JobQuestion{ID: uuid.New().String(), Body: body}
	if s.updateAndBroadcast(job, func(job *model.Job) bool {
		if job.State != model.JobStateRunning {
			return false
		}
		job.State = model.JobStateWaiting
		job.Question = question
		return true
	}) == nil {
		return model.JobAnswerParams{}, context.Canceled
	}
	s.releaseSlot(run)
	answer, err := s.awaitAnswer(ctx, job, run.answers, question)
	if err != nil {
		return answer, err
	}
	// The answered job queues for a slot again, beside jobs not yet started.
	if !s.takeSlot(ctx) {
		if err := ctx.Err(); err != nil {
			return model.JobAnswerParams{}, err
		}
		return model.JobAnswerParams{}, errStopping
	}
	run.holdsSlot = true
	return answer, nil
}

// awaitAnswer waits for the answer to question, and fails the job when nobody
// answers in time or the service stops first.
func (s *jobService) awaitAnswer(ctx context.Context, job *model.Job, answers <-chan model.JobAnswerParams, question *model.JobQuestion) (model.JobAnswerParams, error) {
	timer := time.NewTimer(s.answerTimeout)
	defer timer.Stop()
	var cause error
	select {
	case answer := <-answers:
		return answer, nil
	case <-ctx.Done():
		return model.JobAnswerParams{}, ctx.Err()
	case <-s.stopCh:
		cause = errStopping
	case <-timer.C:
		cause = errNoAnswer
	}
	if s.updateAndBroadcast(job, func(job *model.Job) bool {
		if job.State != model.JobStateWaiting || job.Question != question {
			return false
		}
		job.State = model.JobStateFailed
		job.Question = nil
		job.Error = cause.Error()
		job.CompletedAt = time.Now()
		return true
	}) != nil {
		return model.JobAnswerParams{}, cause
	}
	// An answer took the question first and is on its way.
	select {
	case answer := <-answers:
		return answer, nil
	case <-ctx.Done():
		return model.JobAnswerParams{}, ctx.Err()
	}
}

// Answer replies to the question a waiting job asks.
func (s *jobService) Answer(ctx context.Context, jobID string, params model.JobAnswerParams) (*model.Job, error) {
	value, ok := s.allJobs.Load(jobID)
	if !ok {
		return nil, ErrJobNotFound
	}
	job := value.(*model.Job)
	if !canAccessJob(ctx, job) {
		return nil, ErrJobNotFound
	}
	running, executing := s.jobs.Load(jobID)
	answerErr := ErrNoSuchQuestion
	snapshot := s.updateAndBroadcast(job, func(job *model.Job) bool {
		if !executing || job.State != model.JobStateWaiting || job.Question == nil || job.Question.ID != params.QuestionID {
			return false
		}
		if !job.Question.Body.Accepts(params.Answer) {
			answerErr = ErrInvalidJobAnswer
			return false
		}
		job.State = model.JobStateRunning
		job.Question = nil
		return true
	})
	if snapshot == nil {
		return nil, answerErr
	}
	running.(*runningJob).answers <- params
	return snapshot, nil
}
