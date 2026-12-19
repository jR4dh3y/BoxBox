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
	// JobTypeCompress writes its sources into one new ZIP archive.
	JobTypeCompress JobType = "compress"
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
	Skipped    int    `json:"skipped,omitzero"`
	SourcePath string `json:"sourcePath"`
	// SourcePaths is every item a compress job archives; SourcePath is the first.
	SourcePaths []string `json:"sourcePaths,omitempty"`
	// DestPath of a compress job is the archive. Until the job completes it is
	// the first name that was free; the archive takes the first free one when
	// it is published.
	DestPath           string           `json:"destPath,omitempty"`
	ResolvedSourcePath string           `json:"-"`
	ResolvedSources    []ResolvedSource `json:"-"`
	ResolvedDestPath   string           `json:"-"`
	ResolvedSourceRoot string           `json:"-"`
	ResolvedDestRoot   string           `json:"-"`
	Error              string           `json:"error,omitempty"`
	// Mode is the permission bits a chmod job applies, 0 to 0o777.
	Mode        uint32    `json:"-"`
	CreatedAt   time.Time `json:"createdAt"`
	StartedAt   time.Time `json:"startedAt,omitzero"`
	CompletedAt time.Time `json:"completedAt,omitzero"`
}

// ResolvedSource is a confined real path and the real root of its mount.
type ResolvedSource struct {
	Path string
	Root string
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
	// DestPath is a compress job's archive, which takes its final name as the job completes.
	DestPath string `json:"destPath,omitempty"`
}

// Update is the job's WebSocket progress message.
func (j *Job) Update() JobUpdate {
	update := JobUpdate{JobID: j.ID, State: j.State, Progress: j.Progress, Error: j.Error, Revision: j.Revision, Question: j.Question, Skipped: j.Skipped}
	if j.Type == JobTypeCompress {
		update.DestPath = j.DestPath
	}
	return update
}

// JobParams contains parameters for creating a new job. A compress job takes
// SourcePaths instead of SourcePath, and DestPath names the folder the archive
// goes in, the first source's folder when empty.
type JobParams struct {
	Type        JobType  `json:"type"`
	SourcePath  string   `json:"sourcePath"`
	SourcePaths []string `json:"sourcePaths,omitempty"`
	DestPath    string   `json:"destPath,omitempty"`
	Ask         bool     `json:"ask,omitempty"`
	// Mode is required for chmod and refused for every other type.
	Mode *uint32 `json:"mode,omitempty"`
}

// IsTerminal returns true if the job state is a terminal state
func (s JobState) IsTerminal() bool {
	return s == JobStateCompleted || s == JobStateFailed || s == JobStateCancelled
}

// IsValid returns true if the job type is valid
func (t JobType) IsValid() bool {
	return t == JobTypeCopy || t == JobTypeMove || t == JobTypeDelete || t == JobTypeChmod || t == JobTypeCompress
}
