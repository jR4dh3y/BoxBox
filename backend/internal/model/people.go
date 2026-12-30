package model

import (
	"slices"
	"strings"
	"time"
)

// Role distinguishes server owners from standard members.
type Role string

const (
	RoleOwner  Role = "owner"
	RoleMember Role = "member"
)

// ConfigSource records where a user or mount definition originated.
type ConfigSource string

const (
	ConfigSourceGUI   ConfigSource = "gui"
	ConfigSourceYAML  ConfigSource = "yaml"
	ConfigSourceEnv   ConfigSource = "env"
	ConfigSourceSetup ConfigSource = "setup"
)

// GrantLevel names the high-level preset for a folder or item grant.
type GrantLevel string

const (
	GrantLevelView GrantLevel = "view"
	GrantLevelEdit GrantLevel = "edit"
)

// GrantCapabilities expresses the exact actions allowed by a grant.
type GrantCapabilities struct {
	View     bool `json:"view"`
	Download bool `json:"download"`
	Upload   bool `json:"upload"`
	Edit     bool `json:"edit"`
	Delete   bool `json:"delete"`
	Manage   bool `json:"manage"`
}

// CapabilitiesForLevel returns the standard capability bundle for a grant level.
func CapabilitiesForLevel(level GrantLevel) GrantCapabilities {
	if level == GrantLevelEdit {
		return GrantCapabilities{
			View:     true,
			Download: true,
			Upload:   true,
			Edit:     true,
			Delete:   true,
			Manage:   true,
		}
	}
	return GrantCapabilities{
		View:     true,
		Download: true,
	}
}

// CapReadOnly strips all mutating capabilities when the underlying mount or filesystem is read-only.
func (c GrantCapabilities) CapReadOnly() GrantCapabilities {
	return GrantCapabilities{
		View:     c.View,
		Download: c.Download,
	}
}

// Merge returns the union of two capability sets.
func (c GrantCapabilities) Merge(other GrantCapabilities) GrantCapabilities {
	return GrantCapabilities{
		View:     c.View || other.View,
		Download: c.Download || other.Download,
		Upload:   c.Upload || other.Upload,
		Edit:     c.Edit || other.Edit,
		Delete:   c.Delete || other.Delete,
		Manage:   c.Manage || other.Manage,
	}
}

// CanWrite reports whether any mutating capability is enabled.
func (c GrantCapabilities) CanWrite() bool {
	return c.Upload || c.Edit || c.Delete || c.Manage
}

// EffectiveLevel derives the user-facing grant level from capabilities.
func (c GrantCapabilities) EffectiveLevel() GrantLevel {
	if c.CanWrite() {
		return GrantLevelEdit
	}
	return GrantLevelView
}

// NormalizeGrantPath cleans a virtual path into canonical slash-separated form without leading/trailing slashes.
func NormalizeGrantPath(raw string) string {
	cleaned := strings.ReplaceAll(raw, "\\", "/")
	cleaned = strings.Trim(cleaned, "/")
	if cleaned == "" {
		return ""
	}
	parts := strings.Split(cleaned, "/")
	out := make([]string, 0, len(parts))
	for _, p := range parts {
		if p == "" || p == "." {
			continue
		}
		if p == ".." {
			return ""
		}
		out = append(out, p)
	}
	return strings.Join(out, "/")
}

// PathCovers reports whether parent equals target or is an ancestor directory of target.
func PathCovers(parent, target string) bool {
	p := NormalizeGrantPath(parent)
	t := NormalizeGrantPath(target)
	if p == "" || t == "" {
		return false
	}
	return t == p || strings.HasPrefix(t, p+"/")
}

// FolderGrant grants a person access to a virtual folder and its descendants.
type FolderGrant struct {
	ID           string            `json:"id"`
	Path         string            `json:"path"`
	Level        GrantLevel        `json:"level"`
	Capabilities GrantCapabilities `json:"capabilities"`
	Source       string            `json:"source"`
	GrantedBy    string            `json:"grantedBy,omitempty"`
	CreatedAt    time.Time         `json:"createdAt"`
	UpdatedAt    time.Time         `json:"updatedAt"`
}

// GrantInput is the client-supplied grant specification when creating or editing a person or invite.
type GrantInput struct {
	Path         string             `json:"path"`
	Level        GrantLevel         `json:"level"`
	Capabilities *GrantCapabilities `json:"capabilities,omitempty"`
}

// InviteStatus tracks the lifecycle of a single-use invitation.
type InviteStatus string

const (
	InviteStatusPending  InviteStatus = "pending"
	InviteStatusRedeemed InviteStatus = "redeemed"
	InviteStatusRevoked  InviteStatus = "revoked"
	InviteStatusExpired  InviteStatus = "expired"
	InviteStatusReplaced InviteStatus = "replaced"
)

// InviteSummary is the safe public/owner representation of an invitation (no raw token or hash).
type InviteSummary struct {
	ID          string        `json:"id"`
	Username    string        `json:"username,omitempty"`
	DisplayName string        `json:"displayName"`
	Role        Role          `json:"role"`
	Grants      []FolderGrant `json:"grants"`
	CreatedBy   string        `json:"createdBy"`
	CreatedAt   time.Time     `json:"createdAt"`
	ExpiresAt   time.Time     `json:"expiresAt"`
	Status      InviteStatus  `json:"status"`
}

// CreatedInvite returns the single-use link details once at creation time.
type CreatedInvite struct {
	Invite InviteSummary `json:"invite"`
	Token  string        `json:"token"`
	Path   string        `json:"path"`
}

// InvitePreview is returned to an unauthenticated recipient opening an invite link.
type InvitePreview struct {
	ServerName  string        `json:"serverName"`
	DisplayName string        `json:"displayName,omitempty"`
	Username    string        `json:"username,omitempty"`
	Role        Role          `json:"role,omitempty"`
	Grants      []FolderGrant `json:"grants,omitempty"`
	ExpiresAt   *time.Time    `json:"expiresAt,omitempty"`
	Status      InviteStatus  `json:"status"`
	Usable      bool          `json:"usable"`
	Message     string        `json:"message,omitempty"`
}

// NASMapping is an identity reserved for a future login. Numeric IDs stay on the server.
type NASMapping struct {
	Username string `json:"username"`
	Role     Role   `json:"role"`
}

type PeopleOverview struct {
	People           []PersonSummary      `json:"people"`
	UnprovisionedNAS []NASMapping         `json:"unprovisionedNas"`
	Invites          []InviteSummary      `json:"invites"`
	OwnerMigration   OwnerMigrationStatus `json:"ownerMigration"`
	Conflicts        []ConfigConflict     `json:"conflicts"`
}

// PersonSummary describes a BoxBox user for owners in Settings -> Account -> People.
type PersonSummary struct {
	Username      string         `json:"username"`
	DisplayName   string         `json:"displayName"`
	Avatar        string         `json:"avatar,omitempty"`
	Role          Role           `json:"role"`
	Source        ConfigSource   `json:"source"`
	RoleSource    ConfigSource   `json:"roleSource"`
	Locked        bool           `json:"locked"`
	ConfigHint    string         `json:"configHint,omitempty"`
	Conflict      string         `json:"conflict,omitempty"`
	HasPassword   bool           `json:"hasPassword"`
	SSOOnly       bool           `json:"ssoOnly"`
	NASMapped     bool           `json:"nasMapped"`
	Grants        []FolderGrant  `json:"grants"`
	PendingInvite *InviteSummary `json:"pendingInvite,omitempty"`
	CreatedAt     time.Time      `json:"createdAt,omitempty"`
}

// OwnerMigrationStatus describes whether an upgraded deployment needs explicit owner confirmation.
type OwnerMigrationStatus struct {
	Required      bool     `json:"required"`
	Ambiguous     bool     `json:"ambiguous"`
	VerifiedOwner string   `json:"verifiedOwner,omitempty"`
	Candidates    []string `json:"candidates,omitempty"`
	Reason        string   `json:"reason,omitempty"`
}

// EffectiveAccessEntry shows one folder or file a signed-in user can access and why.
type EffectiveAccessEntry struct {
	Path           string            `json:"path"`
	MountName      string            `json:"mountName"`
	Name           string            `json:"name"`
	IsDir          bool              `json:"isDir"`
	Level          GrantLevel        `json:"level"`
	Capabilities   GrantCapabilities `json:"capabilities"`
	Source         string            `json:"source"`
	GrantedBy      string            `json:"grantedBy,omitempty"`
	Available      bool              `json:"available"`
	ReadOnlyReason string            `json:"readOnlyReason,omitempty"`
}

// DirectShareRecord grants another BoxBox user direct access to a file or folder.
type DirectShareRecord struct {
	ID           string            `json:"id"`
	Path         string            `json:"path"`
	Name         string            `json:"name"`
	IsDir        bool              `json:"isDir"`
	Recipient    string            `json:"recipient"`
	GrantedBy    string            `json:"grantedBy"`
	Level        GrantLevel        `json:"level"`
	Capabilities GrantCapabilities `json:"capabilities"`
	Available    bool              `json:"available"`
	CreatedAt    time.Time         `json:"createdAt"`
	UpdatedAt    time.Time         `json:"updatedAt"`
}

// ShareRecipientOption is a minimal non-sensitive person reference shown in Share -> People.
type ShareRecipientOption struct {
	Username    string `json:"username"`
	DisplayName string `json:"displayName"`
	Role        Role   `json:"role"`
}

// SessionInfo describes an active browser session for Settings -> Account -> Sessions.
type SessionInfo struct {
	SessionID      string    `json:"sessionId"`
	DeviceLabel    string    `json:"deviceLabel"`
	AuthMethod     string    `json:"authMethod"`
	CreatedAt      time.Time `json:"createdAt"`
	LastActivityAt time.Time `json:"lastActivityAt"`
	ExpiresAt      time.Time `json:"expiresAt"`
	IsCurrent      bool      `json:"isCurrent"`
}

// GrantValidationIssue reports a single row whose access changed or is impossible during submit/review.
type GrantValidationIssue struct {
	Path   string `json:"path"`
	Code   string `json:"code"`
	Reason string `json:"reason"`
}

// GrantDiff summarizes lost or reduced rights when editing a person.
type GrantDiff struct {
	Removed []FolderGrant `json:"removed"`
	Reduced []FolderGrant `json:"reduced"`
	Added   []FolderGrant `json:"added"`
}

// ConfigConflict reports a configuration conflict between YAML, environment, and GUI records without secrets.
type ConfigConflict struct {
	Kind    string   `json:"kind"` // "user" | "mount" | "owner"
	Key     string   `json:"key"`
	Sources []string `json:"sources"`
	Winner  string   `json:"winner"`
	Message string   `json:"message"`
}

// CloneGrants returns a deep-enough copy of grants for safe concurrent reads.
func CloneGrants(grants []FolderGrant) []FolderGrant {
	if len(grants) == 0 {
		return []FolderGrant{}
	}
	return slices.Clone(grants)
}
