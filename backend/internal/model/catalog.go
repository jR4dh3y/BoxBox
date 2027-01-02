package model

import (
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
)

// CatalogItem is a file as search, the gallery, smart folders and collections
// show it: the file's live details plus what the catalog read from it.
type CatalogItem struct {
	FileInfo
	Kind catalog.Kind `json:"kind"`
	// Date is the local wall-clock time the gallery groups by: the capture
	// time when the file records one, else the modified time.
	Date       string `json:"date"`
	TakenAt    string `json:"takenAt,omitempty"`
	Width      int    `json:"width,omitempty"`
	Height     int    `json:"height,omitempty"`
	DurationMs int64  `json:"durationMs,omitempty"`
	Camera     string `json:"camera,omitempty"`
}

// LocalTimeLayout writes a floating wall-clock time without a zone.
const LocalTimeLayout = "2006-01-02T15:04:05"

// SearchMatch says why a result matched.
type SearchMatch struct {
	Kind MatchKind `json:"kind"`
	// Source says where matched words were found.
	Source catalog.Source `json:"source,omitempty"`
	// Page is a PDF page or a slide, counted from 1.
	Page int `json:"page,omitempty"`
	// AtMs is the moment in a recording or video.
	AtMs    *int64        `json:"atMs,omitempty"`
	Snippet []SnippetPart `json:"snippet,omitempty"`
}

type MatchKind string

const (
	MatchName    MatchKind = "name"
	MatchText    MatchKind = "text"
	MatchMeaning MatchKind = "meaning"
)

// SnippetPart is a run of a snippet's text; Match marks searched words.
type SnippetPart struct {
	Text  string `json:"text"`
	Match bool   `json:"match,omitempty"`
}

// SearchResult is one file a search found.
type SearchResult struct {
	CatalogItem
	Match *SearchMatch `json:"match,omitempty"`
}

// SearchCoverage says where results came from.
type SearchCoverage string

const (
	// CoverageCatalog means the whole searched folder is indexed.
	CoverageCatalog SearchCoverage = "catalog"
	// CoveragePartial means some of it is indexed; names elsewhere came from a scan.
	CoveragePartial SearchCoverage = "partial"
	// CoverageNames means nothing searched is indexed; only names were matched.
	CoverageNames SearchCoverage = "names"
)

// MeaningState says whether search by meaning took part.
type MeaningState string

const (
	MeaningOn          MeaningState = "on"
	MeaningOff         MeaningState = "off"
	MeaningUnavailable MeaningState = "unavailable"
	MeaningLimit       MeaningState = "limit"
)

// CatalogStatus is everything Settings shows about indexing. Owners only.
type CatalogStatus struct {
	Paused      bool               `json:"paused"`
	PollMinutes int                `json:"pollMinutes"`
	Folders     []CatalogFolder    `json:"folders"`
	Exclusions  []CatalogExclusion `json:"exclusions"`
	Storage     CatalogStorage     `json:"storage"`
}

type CatalogFolder struct {
	ID           int64              `json:"id"`
	Path         string             `json:"path"`
	Name         string             `json:"name"`
	AddedBy      string             `json:"addedBy"`
	AddedAt      time.Time          `json:"addedAt"`
	ReadContents bool               `json:"readContents"`
	State        CatalogFolderState `json:"state"`
	Watch        CatalogWatch       `json:"watch"`
	Files        int                `json:"files"`
	// Pending counts files whose contents are still to be read.
	Pending   int        `json:"pending"`
	ScannedAt *time.Time `json:"scannedAt,omitempty"`
	// Consent lists what this folder may send to the current processor.
	Consent []catalog.DataKind `json:"consent"`
}

type CatalogFolderState struct {
	Kind CatalogFolderStateKind `json:"kind"`
	// Seen counts the items found so far while indexing.
	Seen   int    `json:"seen,omitempty"`
	Reason string `json:"reason,omitempty"`
}

// LibraryFolder is an indexed folder, or the part of one, that a person can
// see, by the path they reach it by. Its state carries no reason, which is
// for owners.
type LibraryFolder struct {
	Path  string             `json:"path"`
	Name  string             `json:"name"`
	State CatalogFolderState `json:"state"`
}

type CatalogFolderStateKind string

const (
	FolderIndexing    CatalogFolderStateKind = "indexing"
	FolderReady       CatalogFolderStateKind = "ready"
	FolderPaused      CatalogFolderStateKind = "paused"
	FolderUnavailable CatalogFolderStateKind = "unavailable"
)

type CatalogWatch struct {
	Kind CatalogWatchKind `json:"kind"`
	// Reason says why a folder is checked on a timer instead.
	Reason       CatalogPollReason `json:"reason,omitempty"`
	EveryMinutes int               `json:"everyMinutes,omitempty"`
}

type CatalogWatchKind string

const (
	WatchLive    CatalogWatchKind = "live"
	WatchPolling CatalogWatchKind = "polling"
)

type CatalogPollReason string

const (
	// PollNetwork is a network or FUSE mount, whose other writers inotify cannot see.
	PollNetwork CatalogPollReason = "network"
	// PollLimit means the kernel's limit on watched folders was reached.
	PollLimit CatalogPollReason = "limit"
	// PollUnsupported means this system cannot watch folders.
	PollUnsupported CatalogPollReason = "unsupported"
)

type CatalogExclusion struct {
	ID    int64                 `json:"id"`
	Kind  catalog.ExclusionKind `json:"kind"`
	Value string                `json:"value"`
}

type CatalogStorage struct {
	SettingsBytes  int64 `json:"settingsBytes"`
	CatalogBytes   int64 `json:"catalogBytes"`
	ThumbnailBytes int64 `json:"thumbnailBytes"`
}

// ProcessingStatus is everything Settings shows about who processes data.
type ProcessingStatus struct {
	Provider   catalog.Provider `json:"provider"`
	Endpoint   string           `json:"endpoint,omitempty"`
	EmbedModel string           `json:"embedModel,omitempty"`
	ReadModel  string           `json:"readModel,omitempty"`
	KeySet     bool             `json:"keySet"`
	// ManagedBy is set when config.yaml or the environment fixes the choice.
	ManagedBy   ConfigSource           `json:"managedBy,omitempty"`
	Destination *ProcessingDestination `json:"destination,omitempty"`
	Paused      bool                   `json:"paused"`
	Limit       ProcessingLimit        `json:"limit"`
	Usage       ProcessingUsage        `json:"usage"`
	State       ProcessingState        `json:"state"`
	// Sends lists, per folder, what goes to the processor.
	Sends  []ProcessingSend `json:"sends"`
	Inputs ProcessingInputs `json:"inputs"`
}

type ProcessingDestination struct {
	Kind string `json:"kind"`
	Host string `json:"host"`
}

// ProcessingLimit is a monthly budget; 0 means no limit.
type ProcessingLimit struct {
	Requests int64 `json:"requests"`
	Tokens   int64 `json:"tokens"`
}

type ProcessingUsage struct {
	Month     string `json:"month"`
	Requests  int64  `json:"requests"`
	Tokens    int64  `json:"tokens"`
	BytesSent int64  `json:"bytesSent"`
}

type ProcessingState struct {
	Kind    ProcessingStateKind `json:"kind"`
	Waiting int                 `json:"waiting,omitempty"`
	Reason  string              `json:"reason,omitempty"`
}

type ProcessingStateKind string

const (
	ProcessingOff         ProcessingStateKind = "off"
	ProcessingIdle        ProcessingStateKind = "idle"
	ProcessingWorking     ProcessingStateKind = "working"
	ProcessingPaused      ProcessingStateKind = "paused"
	ProcessingLimitHit    ProcessingStateKind = "limit"
	ProcessingUnreachable ProcessingStateKind = "unreachable"
	ProcessingKeyMissing  ProcessingStateKind = "key-missing"
)

type ProcessingSend struct {
	FolderID int64              `json:"folderId"`
	Path     string             `json:"path"`
	Kinds    []catalog.DataKind `json:"kinds"`
}

type ProcessingInputs struct {
	Image bool `json:"image"`
	Audio bool `json:"audio"`
}

// SmartFolder is a saved query owned by one person.
type SmartFolder struct {
	ID    string        `json:"id"`
	Name  string        `json:"name"`
	Query catalog.Query `json:"query"`
	// Count is how many files match now. Like the gallery's month counts it
	// follows BoxBox grants, so in NAS mode it can include files the
	// account's filesystem permissions hide.
	Count int `json:"count"`
	// Cover is the first few items the account can open, for its card.
	Cover     []CatalogItem `json:"cover"`
	CreatedAt time.Time     `json:"createdAt"`
	UpdatedAt time.Time     `json:"updatedAt"`
}

// Collection is a set of files one person picked.
type Collection struct {
	ID   string `json:"id"`
	Name string `json:"name"`
	// Count is every item, including any that no longer open.
	Count int `json:"count"`
	// Cover is the first few items the account can open, newest added first.
	Cover     []CatalogItem `json:"cover"`
	CreatedAt time.Time     `json:"createdAt"`
	UpdatedAt time.Time     `json:"updatedAt"`
}
