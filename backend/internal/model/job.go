package model

import "time"

// JobType represents the type of background job
type JobType string

const (
	JobTypeCopy   JobType = "copy"
	JobTypeMove   JobType = "move"
	JobTypeDelete JobType = "delete"
	// JobTypeChmod gives everything inside a folder that folder's permissions.
	JobTypeChmod JobType = "chmod"
)

// JobState represents the current state of a job
type JobState string

const (
	JobStatePending   JobState = "pending"
	JobStateRunning   JobState = "running"
	JobStateWaiting   JobState = "waiting" // an asking job paused on its Question
	JobStateCompleted JobState = "completed"
	JobStateFailed    JobState = "failed"
	JobStateCancelled JobState = "cancelled"
)

// Job represents a background job for file operations
type Job struct {
	ID       string   `json:"id"`
	Owner    string   `json:"-"`
	Type     JobType  `json:"type"`
	State    JobState `json:"state"`
	Progress int      `json:"progress"` // 0-100
	// Revision grows with every change, so a client can tell which of two
	// snapshots or updates of one job is newer.
	Revision uint64 `json:"revision,omitzero"`
	// BytesTotal is set once a copy knows its size; zero means unknown or empty.
	BytesTotal int64 `json:"bytesTotal,omitzero"`
	// Ask makes a copy or move ask about taken names, failures and space
	// instead of failing; without it the job fails on the first problem.
	Ask bool `json:"-"`
	// Question is set exactly while State is waiting. It is never mutated.
	Question *JobQuestion `json:"question,omitempty"`
	// Skipped counts the items left as they were: those an answer left out of
	// a copy or move, and those a chmod could not change (not the user's, or
	// unreadable).
	Skipped            int    `json:"skipped,omitzero"`
	SourcePath         string `json:"sourcePath"`
	DestPath           string `json:"destPath,omitempty"`
	ResolvedSourcePath string `json:"-"`
	ResolvedDestPath   string `json:"-"`
	ResolvedSourceRoot string `json:"-"`
	ResolvedDestRoot   string `json:"-"`
	Error              string `json:"error,omitempty"`
	// Mode is the permission bits a chmod job applies, 0 to 0o777.
	Mode        uint32    `json:"-"`
	CreatedAt   time.Time `json:"createdAt"`
	StartedAt   time.Time `json:"startedAt,omitzero"`
	CompletedAt time.Time `json:"completedAt,omitzero"`
}

// JobUpdate represents a progress update for a job sent via WebSocket
type JobUpdate struct {
	JobID    string   `json:"jobId"`
	State    JobState `json:"state"`
	Progress int      `json:"progress"`
	Error    string   `json:"error,omitempty"`
	Revision uint64   `json:"revision,omitzero"`
	// Question and Skipped mirror the Job's fields, so a socket client needs no refetch.
	Question *JobQuestion `json:"question,omitempty"`
	Skipped  int          `json:"skipped,omitzero"`
}

// Update is the job's WebSocket progress message.
func (j *Job) Update() JobUpdate {
	return JobUpdate{JobID: j.ID, State: j.State, Progress: j.Progress, Error: j.Error, Revision: j.Revision, Question: j.Question, Skipped: j.Skipped}
}

// JobParams contains parameters for creating a new job
type JobParams struct {
	Type       JobType `json:"type"`
	SourcePath string  `json:"sourcePath"`
	DestPath   string  `json:"destPath,omitempty"`
	Ask        bool    `json:"ask,omitempty"`
	// Mode is required for chmod and refused for every other type.
	Mode *uint32 `json:"mode,omitempty"`
}

// IsTerminal returns true if the job state is a terminal state
func (s JobState) IsTerminal() bool {
	return s == JobStateCompleted || s == JobStateFailed || s == JobStateCancelled
}

// IsValid returns true if the job type is valid
func (t JobType) IsValid() bool {
	return t == JobTypeCopy || t == JobTypeMove || t == JobTypeDelete || t == JobTypeChmod
}
