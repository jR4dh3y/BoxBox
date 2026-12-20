package model

import (
	"encoding/json"
	"fmt"
	"time"
)

// JobAnswer is the user's reply to a job's question.
type JobAnswer string

const (
	AnswerSkip    JobAnswer = "skip"
	AnswerRename  JobAnswer = "rename"
	AnswerReplace JobAnswer = "replace"
	AnswerMerge   JobAnswer = "merge"
	AnswerRetry   JobAnswer = "retry"
	// AnswerContinue starts a transfer despite too little free space.
	AnswerContinue JobAnswer = "continue"
)

// ParseJobAnswer accepts only the answers a question can take.
func ParseJobAnswer(value string) (JobAnswer, bool) {
	switch answer := JobAnswer(value); answer {
	case AnswerSkip, AnswerRename, AnswerReplace, AnswerMerge, AnswerRetry, AnswerContinue:
		return answer, true
	}
	return "", false
}

// JobAnswerParams answers the question with QuestionID. ApplyToRest makes the
// job answer later questions of the same kind the same way.
type JobAnswerParams struct {
	QuestionID  string
	Answer      JobAnswer
	ApplyToRest bool
}

// JobQuestion is what a waiting job asks. Body is one of ConflictQuestion,
// FailedQuestion or NoSpaceQuestion.
type JobQuestion struct {
	ID   string
	Body QuestionBody
}

// QuestionBody is sealed: only this package's question kinds implement it.
type QuestionBody interface {
	// Accepts reports whether answer is a valid reply to this question.
	Accepts(answer JobAnswer) bool
	questionKind() string
}

// EntrySide describes one side of a name conflict.
type EntrySide struct {
	IsDir    bool      `json:"isDir"`
	Size     int64     `json:"size"`
	Modified time.Time `json:"modified"`
}

// ConflictQuestion: Name is taken in the folder at virtual path Parent.
// RenameTo is the free name Rename uses.
type ConflictQuestion struct {
	Name     string    `json:"name"`
	Parent   string    `json:"parent"`
	Existing EntrySide `json:"existing"`
	Incoming EntrySide `json:"incoming"`
	RenameTo string    `json:"renameTo"`
	// CanMerge is set for a folder arriving onto a folder.
	CanMerge bool `json:"canMerge"`
	// CanReplace is false when the incoming item is inside the existing one.
	CanReplace bool `json:"canReplace"`
}

func (q ConflictQuestion) Accepts(answer JobAnswer) bool {
	switch answer {
	case AnswerSkip, AnswerRename:
		return true
	case AnswerReplace:
		return q.CanReplace
	case AnswerMerge:
		return q.CanMerge
	}
	return false
}

func (ConflictQuestion) questionKind() string { return "conflict" }

// FailedQuestion: one step on the item at virtual path Path failed.
type FailedQuestion struct {
	Path  string `json:"path"`
	Error string `json:"error"`
}

func (FailedQuestion) Accepts(answer JobAnswer) bool {
	return answer == AnswerSkip || answer == AnswerRetry
}

func (FailedQuestion) questionKind() string { return "failed" }

// NoSpaceQuestion: the transfer needs Needed bytes and the destination has Free.
type NoSpaceQuestion struct {
	Needed uint64 `json:"needed"`
	Free   uint64 `json:"free"`
}

// Accepts only Continue; cancelling the job is the other choice.
func (NoSpaceQuestion) Accepts(answer JobAnswer) bool { return answer == AnswerContinue }

func (NoSpaceQuestion) questionKind() string { return "noSpace" }

// MarshalJSON writes the body's fields beside "id" and "kind".
func (q JobQuestion) MarshalJSON() ([]byte, error) {
	type header struct {
		ID   string `json:"id"`
		Kind string `json:"kind"`
	}
	head := header{ID: q.ID}
	switch body := q.Body.(type) {
	case ConflictQuestion:
		head.Kind = body.questionKind()
		return json.Marshal(struct {
			header
			ConflictQuestion
		}{head, body})
	case FailedQuestion:
		head.Kind = body.questionKind()
		return json.Marshal(struct {
			header
			FailedQuestion
		}{head, body})
	case NoSpaceQuestion:
		head.Kind = body.questionKind()
		return json.Marshal(struct {
			header
			NoSpaceQuestion
		}{head, body})
	}
	return nil, fmt.Errorf("unknown job question %T", q.Body)
}
