package service

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"maps"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"
	"unicode"
	"unicode/utf8"
	"uuid"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/websocket"
	"golang.org/x/crypto/bcrypt"
)

var (
	ErrOwnerRequired          = errors.New("owner role is required for this action")
	ErrOwnerMigrationRequired = errors.New("owner migration is required before managing people or storage")
	ErrLastOwner              = errors.New("cannot remove or demote the last owner")
	ErrPersonNotFound         = errors.New("person not found")
	ErrPersonAlreadyExists    = errors.New("username already exists")
	ErrInviteUnavailable      = errors.New("invitation is invalid, revoked, or no longer available")
	ErrInviteExpired          = errors.New("invitation has expired")
	ErrInviteUsed             = errors.New("invitation has already been used")
	ErrDirectShareNotFound    = errors.New("shared access entry not found")
	ErrInvalidGrantInput      = errors.New("invalid folder grant")
)

// GrantValidationError carries per-row validation issues when folder access changed before submit.
type GrantValidationError struct {
	Issues []model.GrantValidationIssue
}

func (e *GrantValidationError) Error() string {
	if len(e.Issues) == 0 {
		return "selected folder access changed"
	}
	return e.Issues[0].Reason
}

type guiPersonRecord struct {
	Username     string              `json:"username"`
	DisplayName  string              `json:"displayName"`
	Avatar       string              `json:"avatar,omitempty"`
	Role         model.Role          `json:"role"`
	PasswordHash string              `json:"passwordHash,omitempty"`
	Grants       []model.FolderGrant `json:"grants"`
	CreatedAt    time.Time           `json:"createdAt"`
	UpdatedAt    time.Time           `json:"updatedAt"`
}

type inviteRecord struct {
	ID          string              `json:"id"`
	Username    string              `json:"username,omitempty"`
	DisplayName string              `json:"displayName"`
	Role        model.Role          `json:"role"`
	Grants      []model.FolderGrant `json:"grants"`
	CreatedBy   string              `json:"createdBy"`
	CreatedAt   time.Time           `json:"createdAt"`
	ExpiresAt   time.Time           `json:"expiresAt"`
	Status      model.InviteStatus  `json:"status"`
	TokenHash   string              `json:"tokenHash"`
}

type peopleStoreData struct {
	Version       int                                `json:"version"`
	OwnerMigrated bool                               `json:"ownerMigrated"`
	People        map[string]guiPersonRecord         `json:"people"`
	Invites       map[string]inviteRecord            `json:"invites"`
	DirectShares  map[string]model.DirectShareRecord `json:"directShares"`
}

// PeopleServiceConfig configures PeopleService.
type PeopleServiceConfig struct {
	DataDir          string
	ServerName       string
	ConfigFile       string
	DeclarativeUsers map[string]string
	SSOUsers         []string
	DeclarativeSrc   map[string]model.ConfigSource
	DeclarativeOwner []string
	OwnerSource      model.ConfigSource
	NASIdentities    map[string]model.NASIdentity
	BaseConflicts    []model.ConfigConflict
	Auth             AuthService
	Connect          *ConnectService
	Mounts           *MountRegistry
	Recent           *RecentStore
	Hub              *websocket.Hub
	DevMode          bool
}

// PeopleService manages accounts, owner migration, folder grants, single-use invites,
// direct people sharing, and per-path authorization.
type PeopleService struct {
	fs               filesystem.FS
	storePath        string
	serverName       string
	configFile       string
	declarativeUsers map[string]string
	ssoUsers         map[string]struct{}
	declarativeSrc   map[string]model.ConfigSource
	declarativeOwner map[string]struct{}
	ownerSource      model.ConfigSource
	nasIdentities    map[string]model.NASIdentity
	baseConflicts    []model.ConfigConflict
	auth             AuthService
	connect          *ConnectService
	mounts           *MountRegistry
	recent           *RecentStore
	hub              *websocket.Hub
	devMode          bool
	now              func() time.Time

	mu    sync.RWMutex
	store peopleStoreData
}

// NewPeopleService loads persisted GUI accounts, roles, grants, invites, and direct shares,
// adopts GUI password accounts into AuthService/ConnectService, and computes owner migration state.
func NewPeopleService(fsys filesystem.FS, cfg PeopleServiceConfig) (*PeopleService, error) {
	if cfg.DataDir == "" {
		cfg.DataDir = config.DefaultDataDir
	}
	serverName := strings.TrimSpace(cfg.ServerName)
	if serverName == "" {
		serverName = "Home server"
	}
	sso := make(map[string]struct{}, len(cfg.SSOUsers))
	for _, u := range cfg.SSOUsers {
		sso[u] = struct{}{}
	}
	declOwners := make(map[string]struct{}, len(cfg.DeclarativeOwner))
	for _, o := range cfg.DeclarativeOwner {
		o = strings.TrimSpace(o)
		if o != "" {
			declOwners[o] = struct{}{}
		}
	}
	srcCopy := make(map[string]model.ConfigSource, len(cfg.DeclarativeSrc))
	maps.Copy(srcCopy, cfg.DeclarativeSrc)

	s := &PeopleService{
		fs:               fsys,
		storePath:        filepath.Join(cfg.DataDir, config.PeopleStoreFileName),
		serverName:       serverName,
		configFile:       cfg.ConfigFile,
		declarativeUsers: maps.Clone(cfg.DeclarativeUsers),
		ssoUsers:         sso,
		declarativeSrc:   srcCopy,
		declarativeOwner: declOwners,
		ownerSource:      cfg.OwnerSource,
		nasIdentities:    maps.Clone(cfg.NASIdentities),
		baseConflicts:    slices.Clone(cfg.BaseConflicts),
		auth:             cfg.Auth,
		connect:          cfg.Connect,
		mounts:           cfg.Mounts,
		recent:           cfg.Recent,
		hub:              cfg.Hub,
		devMode:          cfg.DevMode,
		now:              time.Now,
		store: peopleStoreData{
			Version:      1,
			People:       make(map[string]guiPersonRecord),
			Invites:      make(map[string]inviteRecord),
			DirectShares: make(map[string]model.DirectShareRecord),
		},
	}
	if err := s.loadStoreLocked(); err != nil {
		return nil, err
	}
	// Adopt persisted GUI password accounts into AuthService and ConnectService so they survive restarts.
	for username, rec := range s.store.People {
		if _, isDecl := s.declarativeUsers[username]; isDecl {
			continue
		}
		if rec.PasswordHash == "" {
			continue
		}
		if s.auth != nil {
			_ = s.auth.AdoptPasswordUser(username, rec.PasswordHash)
		}
		if s.connect != nil {
			s.connect.NoteAccount(username)
		}
	}
	return s, nil
}

// ServerName returns the human-readable server label shown in Account and Invite screens.
func (s *PeopleService) ServerName() string {
	return s.serverName
}

// AccountExists reports whether username is known via YAML, env, OIDC, setup, or GUI storage.
func (s *PeopleService) AccountExists(username string) bool {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.accountExistsLocked(username)
}

// NoteSetupOwner marks the newly created first-run setup account as a migrated owner.
func (s *PeopleService) NoteSetupOwner(username, avatar string) {
	s.mu.Lock()
	defer s.mu.Unlock()
	now := s.now().UTC()
	rec := s.store.People[username]
	rec.Username = username
	if rec.DisplayName == "" {
		rec.DisplayName = username
	}
	if avatar != "" && ValidAvatarPreset(avatar) {
		rec.Avatar = avatar
	}
	rec.Role = model.RoleOwner
	if rec.CreatedAt.IsZero() {
		rec.CreatedAt = now
	}
	rec.UpdatedAt = now
	s.store.People[username] = rec
	s.store.OwnerMigrated = true
	s.declarativeSrc[username] = model.ConfigSourceSetup
	_ = s.saveStoreLocked()
}

// OwnerMigrationStatus computes whether a legacy installation must confirm or declare an owner.
func (s *PeopleService) OwnerMigrationStatus() model.OwnerMigrationStatus {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.ownerMigrationLocked()
}

func (s *PeopleService) ownerMigrationLocked() model.OwnerMigrationStatus {
	if s.devMode {
		return model.OwnerMigrationStatus{Required: false}
	}
	if len(s.declarativeOwner) > 0 || s.store.OwnerMigrated {
		return model.OwnerMigrationStatus{Required: false}
	}
	// Check if any persisted owner already exists in store.
	for _, p := range s.store.People {
		if p.Role == model.RoleOwner && s.accountExistsLocked(p.Username) {
			return model.OwnerMigrationStatus{Required: false}
		}
	}
	// Collect all legacy configured accounts.
	candidates := s.allAccountNamesLocked()
	if len(candidates) == 0 {
		return model.OwnerMigrationStatus{Required: false}
	}
	if len(candidates) == 1 {
		return model.OwnerMigrationStatus{
			Required:      true,
			Ambiguous:     false,
			VerifiedOwner: candidates[0],
			Candidates:    candidates,
			Reason:        fmt.Sprintf("Confirm %s as the server owner to enable People and Server storage controls.", candidates[0]),
		}
	}
	return model.OwnerMigrationStatus{
		Required:   true,
		Ambiguous:  true,
		Candidates: candidates,
		Reason:     "Multiple legacy accounts exist without an explicit owner. Set `owners:` in config.yaml or BOXBOX_OWNERS in the environment and restart.",
	}
}

// MigrateLegacyOwner explicitly migrates a verified single legacy owner.
// When multiple legacy accounts exist, operator selection via config/env is required.
func (s *PeopleService) MigrateLegacyOwner(actor, targetUsername string) (model.OwnerMigrationStatus, error) {
	s.mu.Lock()
	defer s.mu.Unlock()
	status := s.ownerMigrationLocked()
	if !status.Required {
		return status, nil
	}
	if status.Ambiguous {
		return status, ErrOwnerMigrationRequired
	}
	if targetUsername == "" {
		targetUsername = status.VerifiedOwner
	}
	if actor != status.VerifiedOwner || targetUsername != status.VerifiedOwner {
		return status, ErrOwnerRequired
	}
	now := s.now().UTC()
	rec := s.store.People[targetUsername]
	rec.Username = targetUsername
	if rec.DisplayName == "" {
		rec.DisplayName = targetUsername
	}
	rec.Role = model.RoleOwner
	if rec.CreatedAt.IsZero() {
		rec.CreatedAt = now
	}
	rec.UpdatedAt = now
	s.store.People[targetUsername] = rec
	s.store.OwnerMigrated = true
	if err := s.saveStoreLocked(); err != nil {
		return status, err
	}
	return model.OwnerMigrationStatus{Required: false}, nil
}

// IsOwner reports whether username has active owner privileges.
func (s *PeopleService) IsOwner(username string) bool {
	if s.devMode {
		return true
	}
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.isOwnerLocked(username)
}

func (s *PeopleService) isOwnerLocked(username string) bool {
	if s.devMode {
		return true
	}
	if username == "" {
		return false
	}
	if _, ok := s.declarativeOwner[username]; ok {
		return true
	}
	if rec, ok := s.store.People[username]; ok && rec.Role == model.RoleOwner {
		return true
	}
	return false
}

// RoleOf returns the effective role of username.
func (s *PeopleService) RoleOf(username string) model.Role {
	if s.IsOwner(username) {
		return model.RoleOwner
	}
	return model.RoleMember
}

func (s *PeopleService) ProfileOf(username string) (displayName, avatar string) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.displayNameLocked(username), s.store.People[username].Avatar
}

// RequireOwner enforces owner access and surfaces owner migration when needed.
func (s *PeopleService) RequireOwner(username string) error {
	if s.devMode {
		return nil
	}
	s.mu.RLock()
	defer s.mu.RUnlock()
	if s.isOwnerLocked(username) {
		return nil
	}
	if status := s.ownerMigrationLocked(); status.Required {
		return ErrOwnerMigrationRequired
	}
	return ErrOwnerRequired
}

// ListPeople returns all configured + GUI people, pending invites, owner migration status, and config conflicts.
func (s *PeopleService) ListPeople(actor string) (model.PeopleOverview, error) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	if !s.isOwnerLocked(actor) {
		if st := s.ownerMigrationLocked(); st.Required {
			return model.PeopleOverview{}, ErrOwnerMigrationRequired
		}
		return model.PeopleOverview{}, ErrOwnerRequired
	}

	now := s.now().UTC()
	invitesByUser := make(map[string]*model.InviteSummary)
	invites := make([]model.InviteSummary, 0, len(s.store.Invites))
	for _, inv := range s.store.Invites {
		summary := inviteSummary(inv, now)
		invites = append(invites, summary)
		if summary.Status == model.InviteStatusPending && summary.Username != "" {
			cp := summary
			invitesByUser[summary.Username] = &cp
		}
	}
	slices.SortFunc(invites, func(a, b model.InviteSummary) int {
		return b.CreatedAt.Compare(a.CreatedAt)
	})

	conflicts := append([]model.ConfigConflict{}, s.baseConflicts...)
	names := s.allAccountNamesLocked()
	people := make([]model.PersonSummary, 0, len(names))

	for _, username := range names {
		_, inDeclPass := s.declarativeUsers[username]
		_, inSSO := s.ssoUsers[username]
		guiRec, inGUI := s.store.People[username]

		src := model.ConfigSourceGUI
		if ds, ok := s.declarativeSrc[username]; ok {
			src = ds
		} else if inDeclPass || inSSO {
			src = model.ConfigSourceYAML
		}
		locked := src == model.ConfigSourceYAML || src == model.ConfigSourceEnv
		conflictMsg := ""
		if inDeclPass && inGUI && guiRec.PasswordHash != "" {
			conflictMsg = fmt.Sprintf("Account %q exists in both %s and GUI storage; %s credentials take precedence.", username, src, src)
			conflicts = append(conflicts, model.ConfigConflict{
				Kind:    "user",
				Key:     username,
				Sources: []string{string(src), string(model.ConfigSourceGUI)},
				Winner:  string(src),
				Message: conflictMsg,
			})
		}

		role := model.RoleMember
		roleSrc := model.ConfigSourceGUI
		if _, isDeclOwner := s.declarativeOwner[username]; isDeclOwner {
			role = model.RoleOwner
			roleSrc = s.ownerSource
			if roleSrc == "" {
				roleSrc = model.ConfigSourceYAML
			}
		} else if inGUI && guiRec.Role != "" {
			role = guiRec.Role
		}

		displayName := username
		if inGUI && strings.TrimSpace(guiRec.DisplayName) != "" {
			displayName = guiRec.DisplayName
		}
		_, nasMapped := s.nasIdentities[username]
		people = append(people, model.PersonSummary{
			Username:      username,
			DisplayName:   displayName,
			Avatar:        guiRec.Avatar,
			Role:          role,
			Source:        src,
			RoleSource:    roleSrc,
			Locked:        locked,
			ConfigHint:    s.userConfigHint(src, username),
			Conflict:      conflictMsg,
			HasPassword:   inDeclPass || (inGUI && guiRec.PasswordHash != ""),
			SSOOnly:       inSSO && !inDeclPass && !(inGUI && guiRec.PasswordHash != ""),
			NASMapped:     nasMapped,
			Grants:        model.CloneGrants(guiRec.Grants),
			PendingInvite: invitesByUser[username],
			CreatedAt:     guiRec.CreatedAt,
		})
	}
	// A mapping alone cannot receive shares or take part in owner migration.
	unprovisioned := []model.NASMapping{}
	for _, name := range slices.Sorted(maps.Keys(s.nasIdentities)) {
		if !s.accountExistsLocked(name) {
			unprovisioned = append(unprovisioned, model.NASMapping{Username: name, Role: s.roleLocked(name)})
		}
	}
	return model.PeopleOverview{
		People: people, UnprovisionedNAS: unprovisioned, Invites: invites,
		OwnerMigration: s.ownerMigrationLocked(), Conflicts: conflicts,
	}, nil
}

// ListShareRecipients returns minimal person info for the Share -> People picker.
func (s *PeopleService) ListShareRecipients(actor string) []model.ShareRecipientOption {
	s.mu.RLock()
	defer s.mu.RUnlock()
	names := s.allAccountNamesLocked()
	out := make([]model.ShareRecipientOption, 0, len(names))
	for _, u := range names {
		if u == actor {
			continue
		}
		out = append(out, model.ShareRecipientOption{
			Username:    u,
			DisplayName: s.displayNameLocked(u),
			Role:        s.roleLocked(u),
		})
	}
	return out
}

// ValidateGrants rechecks every selected grant path against live authorized mounts and filesystem rights,
// capping capabilities on read-only mounts and returning structured row-level issues when impossible.
func (s *PeopleService) ValidateGrants(ctx context.Context, inputs []model.GrantInput) ([]model.FolderGrant, []model.GrantValidationIssue) {
	now := s.now().UTC()
	grants := make([]model.FolderGrant, 0, len(inputs))
	issues := make([]model.GrantValidationIssue, 0)
	seen := make(map[string]struct{}, len(inputs))

	m := newMounts(s.fs, s.mounts.EffectiveMounts)
	for _, in := range inputs {
		clean := model.NormalizeGrantPath(in.Path)
		if clean == "" || IsTrashReservedPath(clean) {
			issues = append(issues, model.GrantValidationIssue{
				Path:   in.Path,
				Code:   "INVALID_PATH",
				Reason: "Path is invalid or points to protected storage.",
			})
			continue
		}
		if _, dup := seen[clean]; dup {
			continue
		}
		seen[clean] = struct{}{}

		mp, realPath, err := m.resolve(clean, readExisting)
		if err != nil {
			reason := "Folder is no longer available on this server."
			code := "UNAVAILABLE"
			if errors.Is(err, ErrPermissionDenied) || errors.Is(err, fs.ErrPermission) {
				reason = "Server cannot read this folder due to filesystem permissions."
				code = "PERMISSION_DENIED"
			}
			issues = append(issues, model.GrantValidationIssue{Path: clean, Code: code, Reason: reason})
			continue
		}
		status, statusReason := s.mounts.probePathStatus(realPath, mp.ReadOnly)
		if status == model.MountStatusPermissionDenied || status == model.MountStatusUnavailable {
			issues = append(issues, model.GrantValidationIssue{
				Path:   clean,
				Code:   strings.ToUpper(string(status)),
				Reason: statusReason,
			})
			continue
		}

		level := in.Level
		if level != model.GrantLevelEdit {
			level = model.GrantLevelView
		}
		caps := model.CapabilitiesForLevel(level)
		if in.Capabilities != nil {
			caps = *in.Capabilities
			caps.View = true
		}
		readOnly := mp.ReadOnly || status == model.MountStatusReadOnly
		if readOnly && caps.CanWrite() {
			issues = append(issues, model.GrantValidationIssue{
				Path:   clean,
				Code:   "READ_ONLY",
				Reason: "This folder is read-only on the server, so edit access cannot be granted.",
			})
			continue
		}
		grants = append(grants, model.FolderGrant{
			ID:           uuid.New().String(),
			Path:         clean,
			Level:        caps.EffectiveLevel(),
			Capabilities: caps,
			Source:       "direct",
			CreatedAt:    now,
			UpdatedAt:    now,
		})
	}
	return grants, issues
}

// CreatePersonRequest creates a new GUI user with credentials and initial folder grants.
type CreatePersonRequest struct {
	Username    string             `json:"username"`
	DisplayName string             `json:"displayName"`
	Password    string             `json:"password"`
	Confirm     string             `json:"confirm"`
	Role        model.Role         `json:"role"`
	Grants      []model.GrantInput `json:"grants"`
}

// CreatePerson creates a new GUI user account with initial grants, rechecking folder access on submit.
func (s *PeopleService) CreatePerson(ctx context.Context, actor string, req CreatePersonRequest) (*model.PersonSummary, error) {
	if err := s.RequireOwner(actor); err != nil {
		return nil, err
	}
	req.Username = strings.TrimSpace(req.Username)
	req.DisplayName = strings.TrimSpace(req.DisplayName)
	if req.DisplayName == "" {
		req.DisplayName = req.Username
	}
	if req.Role == "" {
		req.Role = model.RoleMember
	}
	if req.Role != model.RoleOwner && req.Role != model.RoleMember {
		return nil, ErrInvalidGrantInput
	}
	if err := validateSetupAccount(req.Username, req.Password, req.Confirm); err != nil {
		return nil, err
	}

	var validatedGrants []model.FolderGrant
	if req.Role != model.RoleOwner {
		grants, issues := s.ValidateGrants(ctx, req.Grants)
		if len(issues) > 0 {
			return nil, &GrantValidationError{Issues: issues}
		}
		for i := range grants {
			grants[i].GrantedBy = actor
		}
		validatedGrants = grants
	}

	hash, err := bcrypt.GenerateFromPassword([]byte(req.Password), bcrypt.DefaultCost)
	if err != nil {
		return nil, err
	}

	s.mu.Lock()
	if s.accountExistsLocked(req.Username) {
		s.mu.Unlock()
		return nil, ErrPersonAlreadyExists
	}
	now := s.now().UTC()
	rec := guiPersonRecord{
		Username:     req.Username,
		DisplayName:  req.DisplayName,
		Role:         req.Role,
		PasswordHash: string(hash),
		Grants:       validatedGrants,
		CreatedAt:    now,
		UpdatedAt:    now,
	}
	s.store.People[req.Username] = rec
	if err := s.saveStoreLocked(); err != nil {
		delete(s.store.People, req.Username)
		s.mu.Unlock()
		return nil, err
	}
	s.mu.Unlock()

	if s.auth != nil {
		_ = s.auth.AdoptPasswordUser(req.Username, rec.PasswordHash)
	}
	if s.connect != nil {
		s.connect.NoteAccount(req.Username)
	}
	return s.personSummary(req.Username), nil
}

// UpdatePersonRequest updates a person's display name, role, and folder grants.
type UpdatePersonRequest struct {
	DisplayName string             `json:"displayName"`
	Role        model.Role         `json:"role"`
	Grants      []model.GrantInput `json:"grants"`
}

// UpdatePersonResult returns the updated person and a summary of added/removed/reduced rights.
type UpdatePersonResult struct {
	Person model.PersonSummary `json:"person"`
	Diff   model.GrantDiff     `json:"diff"`
}

// UpdatePerson edits a person's grants or role while protecting the last owner and declarative role locks.
func (s *PeopleService) UpdatePerson(ctx context.Context, actor, username string, req UpdatePersonRequest) (*UpdatePersonResult, error) {
	if err := s.RequireOwner(actor); err != nil {
		return nil, err
	}
	if req.Role != "" && req.Role != model.RoleOwner && req.Role != model.RoleMember {
		return nil, ErrInvalidGrantInput
	}

	var validatedGrants []model.FolderGrant
	if req.Role != model.RoleOwner {
		grants, issues := s.ValidateGrants(ctx, req.Grants)
		if len(issues) > 0 {
			return nil, &GrantValidationError{Issues: issues}
		}
		for i := range grants {
			grants[i].GrantedBy = actor
		}
		validatedGrants = grants
	}

	s.mu.Lock()
	if !s.accountExistsLocked(username) {
		s.mu.Unlock()
		return nil, ErrPersonNotFound
	}
	currentRole := s.roleLocked(username)
	nextRole := currentRole
	if req.Role != "" {
		nextRole = req.Role
	}
	if _, isDeclOwner := s.declarativeOwner[username]; isDeclOwner && nextRole != model.RoleOwner {
		s.mu.Unlock()
		return nil, ErrConfigLocked
	}
	if currentRole == model.RoleOwner && nextRole != model.RoleOwner && s.ownerCountLocked() <= 1 {
		s.mu.Unlock()
		return nil, ErrLastOwner
	}

	prevRec := s.store.People[username]
	diff := computeGrantDiff(prevRec.Grants, validatedGrants)
	now := s.now().UTC()
	nextRec := prevRec
	nextRec.Username = username
	if strings.TrimSpace(req.DisplayName) != "" {
		nextRec.DisplayName = strings.TrimSpace(req.DisplayName)
	} else if nextRec.DisplayName == "" {
		nextRec.DisplayName = username
	}
	nextRec.Role = nextRole
	if nextRole == model.RoleOwner {
		nextRec.Grants = nil
	} else {
		nextRec.Grants = validatedGrants
	}
	if nextRec.CreatedAt.IsZero() {
		nextRec.CreatedAt = now
	}
	nextRec.UpdatedAt = now
	s.store.People[username] = nextRec
	if err := s.saveStoreLocked(); err != nil {
		s.store.People[username] = prevRec
		s.mu.Unlock()
		return nil, err
	}
	s.mu.Unlock()

	if s.hub != nil {
		s.hub.NotifyAccessChanged(username)
	}
	summary := s.personSummary(username)
	return &UpdatePersonResult{Person: *summary, Diff: diff}, nil
}

// DeletePerson removes a GUI account, revokes all active sessions and paired clients, and cleans up grants.
func (s *PeopleService) DeletePerson(ctx context.Context, actor, username string) error {
	if err := s.RequireOwner(actor); err != nil {
		return err
	}
	s.mu.Lock()
	if !s.accountExistsLocked(username) {
		s.mu.Unlock()
		return ErrPersonNotFound
	}
	if _, isDeclPass := s.declarativeUsers[username]; isDeclPass {
		s.mu.Unlock()
		return ErrConfigLocked
	}
	if _, isSSO := s.ssoUsers[username]; isSSO {
		s.mu.Unlock()
		return ErrConfigLocked
	}
	if s.isOwnerLocked(username) && s.ownerCountLocked() <= 1 {
		s.mu.Unlock()
		return ErrLastOwner
	}
	profilePath := s.profilePathLocked(username)
	prevRec := s.store.People[username]
	prevShares := maps.Clone(s.store.DirectShares)
	delete(s.store.People, username)
	maps.DeleteFunc(s.store.DirectShares, func(_ string, rec model.DirectShareRecord) bool {
		return rec.Recipient == username || rec.GrantedBy == username
	})
	if err := s.saveStoreLocked(); err != nil {
		s.store.People[username] = prevRec
		s.store.DirectShares = prevShares
		s.mu.Unlock()
		return err
	}
	_ = s.fs.Remove(profilePath)
	s.mu.Unlock()

	if s.auth != nil {
		_ = s.auth.RemoveUser(username)
	}
	if s.connect != nil {
		_ = s.connect.RevokeAllForUser(username)
	}
	if s.recent != nil {
		_ = s.recent.Clear(username)
	}
	if s.hub != nil {
		s.hub.DisconnectUser(username)
	}
	return nil
}

// CreateInviteRequest creates a single-use invitation link with explicit expiry and grants.
type CreateInviteRequest struct {
	Username       string             `json:"username"`
	DisplayName    string             `json:"displayName"`
	Role           model.Role         `json:"role"`
	Grants         []model.GrantInput `json:"grants"`
	ExpiresInHours int                `json:"expiresInHours"`
	ReplaceID      string             `json:"replaceId,omitempty"`
}

// CreateInvite generates a single-use invite token, replacing any existing pending invite for the same person/id.
func (s *PeopleService) CreateInvite(ctx context.Context, actor string, req CreateInviteRequest) (*model.CreatedInvite, error) {
	if err := s.RequireOwner(actor); err != nil {
		return nil, err
	}
	req.DisplayName = strings.TrimSpace(req.DisplayName)
	req.Username = strings.TrimSpace(req.Username)
	if req.DisplayName == "" {
		req.DisplayName = req.Username
	}
	if req.DisplayName == "" {
		return nil, ErrSetupUsername
	}
	if req.Username != "" && !model.ValidUsername(req.Username) {
		return nil, ErrSetupUsername
	}
	if req.Role == "" {
		req.Role = model.RoleMember
	}
	if req.Role != model.RoleOwner && req.Role != model.RoleMember {
		return nil, ErrInvalidGrantInput
	}
	hours := req.ExpiresInHours
	if hours <= 0 {
		hours = 72
	}
	if hours > 24*30 {
		hours = 24 * 30
	}

	var validatedGrants []model.FolderGrant
	if req.Role != model.RoleOwner {
		grants, issues := s.ValidateGrants(ctx, req.Grants)
		if len(issues) > 0 {
			return nil, &GrantValidationError{Issues: issues}
		}
		for i := range grants {
			grants[i].GrantedBy = actor
		}
		validatedGrants = grants
	}

	var raw [24]byte
	if _, err := rand.Read(raw[:]); err != nil {
		return nil, err
	}
	token := base64.RawURLEncoding.EncodeToString(raw[:])
	tokenHash := hashInviteToken(token)

	s.mu.Lock()
	if req.Username != "" && s.accountExistsLocked(req.Username) {
		s.mu.Unlock()
		return nil, ErrPersonAlreadyExists
	}
	now := s.now().UTC()
	prevInvites := maps.Clone(s.store.Invites)
	// Replace any previous pending invite matching ReplaceID or same username/displayName.
	for id, existing := range s.store.Invites {
		if existing.Status != model.InviteStatusPending {
			continue
		}
		if (req.ReplaceID != "" && id == req.ReplaceID) ||
			(req.Username != "" && existing.Username == req.Username) ||
			(req.ReplaceID == "" && req.Username == "" && existing.Username == "" && strings.EqualFold(existing.DisplayName, req.DisplayName)) {
			existing.Status = model.InviteStatusReplaced
			s.store.Invites[id] = existing
		}
	}
	inv := inviteRecord{
		ID:          uuid.New().String(),
		Username:    req.Username,
		DisplayName: req.DisplayName,
		Role:        req.Role,
		Grants:      validatedGrants,
		CreatedBy:   actor,
		CreatedAt:   now,
		ExpiresAt:   now.Add(time.Duration(hours) * time.Hour),
		Status:      model.InviteStatusPending,
		TokenHash:   tokenHash,
	}
	s.store.Invites[inv.ID] = inv
	if err := s.saveStoreLocked(); err != nil {
		s.store.Invites = prevInvites
		s.mu.Unlock()
		return nil, err
	}
	s.mu.Unlock()

	return &model.CreatedInvite{
		Invite: inviteSummary(inv, now),
		Token:  token,
		Path:   "/invite/" + token,
	}, nil
}

// RevokeInvite invalidates a pending invitation immediately.
func (s *PeopleService) RevokeInvite(actor, inviteID string) error {
	if err := s.RequireOwner(actor); err != nil {
		return err
	}
	s.mu.Lock()
	inv, ok := s.store.Invites[inviteID]
	if !ok {
		s.mu.Unlock()
		return ErrInviteUnavailable
	}
	prev := inv
	inv.Status = model.InviteStatusRevoked
	s.store.Invites[inviteID] = inv
	if err := s.saveStoreLocked(); err != nil {
		s.store.Invites[inviteID] = prev
		s.mu.Unlock()
		return err
	}
	s.mu.Unlock()
	return nil
}

// InspectInvite returns the public invitation preview for a recipient opening `/invite/{token}`.
func (s *PeopleService) InspectInvite(token string) model.InvitePreview {
	s.mu.RLock()
	defer s.mu.RUnlock()
	now := s.now().UTC()
	inv, found := s.findInviteByTokenLocked(token)
	if !found {
		return model.InvitePreview{
			ServerName: s.serverName,
			Status:     model.InviteStatusRevoked,
			Usable:     false,
			Message:    "This invitation link is invalid or no longer available. Ask the server owner for a new invitation.",
		}
	}
	effStatus := effectiveInviteStatus(inv, now)
	exp := inv.ExpiresAt
	switch effStatus {
	case model.InviteStatusPending:
		return model.InvitePreview{
			ServerName:  s.serverName,
			DisplayName: inv.DisplayName,
			Username:    inv.Username,
			Role:        inv.Role,
			Grants:      model.CloneGrants(inv.Grants),
			ExpiresAt:   &exp,
			Status:      model.InviteStatusPending,
			Usable:      true,
		}
	case model.InviteStatusExpired:
		return model.InvitePreview{
			ServerName: s.serverName,
			Status:     model.InviteStatusExpired,
			ExpiresAt:  &exp,
			Usable:     false,
			Message:    "This invitation has expired. Ask the server owner for a new invitation.",
		}
	case model.InviteStatusRedeemed:
		return model.InvitePreview{
			ServerName: s.serverName,
			Status:     model.InviteStatusRedeemed,
			Usable:     false,
			Message:    "This invitation has already been used. Sign in with your account or ask the server owner for a new invitation.",
		}
	default:
		return model.InvitePreview{
			ServerName: s.serverName,
			Status:     effStatus,
			Usable:     false,
			Message:    "This invitation was revoked or replaced. Ask the server owner for a new invitation.",
		}
	}
}

var ErrInvalidProfile = errors.New("invalid name or avatar")

type RedeemInviteRequest struct {
	Username    string `json:"username"`
	Password    string `json:"password"`
	Confirm     string `json:"confirm"`
	DisplayName string `json:"displayName"`
	Avatar      string `json:"avatar"`
}

// RedeemInvite binds the recipient's profile to the login reserved by the owner.
func (s *PeopleService) RedeemInvite(ctx context.Context, token string, req RedeemInviteRequest) (*TokenPair, *model.PersonSummary, error) {
	username := strings.TrimSpace(req.Username)
	displayName := strings.TrimSpace(req.DisplayName)
	if utf8.RuneCountInString(displayName) > 80 || strings.ContainsFunc(displayName, unicode.IsControl) ||
		!ValidAvatarPreset(req.Avatar) {
		return nil, nil, ErrInvalidProfile
	}
	if err := validateSetupAccount(username, req.Password, req.Confirm); err != nil {
		return nil, nil, err
	}
	hash, err := bcrypt.GenerateFromPassword([]byte(req.Password), bcrypt.DefaultCost)
	if err != nil {
		return nil, nil, err
	}

	s.mu.Lock()
	now := s.now().UTC()
	inv, found := s.findInviteByTokenLocked(token)
	if !found {
		s.mu.Unlock()
		return nil, nil, ErrInviteUnavailable
	}
	effStatus := effectiveInviteStatus(inv, now)
	switch effStatus {
	case model.InviteStatusPending:
	case model.InviteStatusExpired:
		s.mu.Unlock()
		return nil, nil, ErrInviteExpired
	case model.InviteStatusRedeemed:
		s.mu.Unlock()
		return nil, nil, ErrInviteUsed
	default:
		s.mu.Unlock()
		return nil, nil, ErrInviteUnavailable
	}
	if inv.Username != "" {
		username = inv.Username
	}
	// Only an owner-bound invitation can claim a configured identity.
	_, mapped := s.nasIdentities[username]
	_, owner := s.declarativeOwner[username]
	if s.accountExistsLocked(username) || (inv.Username == "" && (mapped || owner)) {
		s.mu.Unlock()
		return nil, nil, ErrPersonAlreadyExists
	}

	prevInv := inv
	inv.Status = model.InviteStatusRedeemed
	inv.Username = username
	s.store.Invites[inv.ID] = inv
	rec := guiPersonRecord{
		Username:     username,
		DisplayName:  displayName,
		Avatar:       req.Avatar,
		Role:         inv.Role,
		PasswordHash: string(hash),
		Grants:       model.CloneGrants(inv.Grants),
		CreatedAt:    now,
		UpdatedAt:    now,
	}
	if rec.DisplayName == "" {
		rec.DisplayName = inv.DisplayName
	}
	s.store.People[username] = rec
	if err := s.saveStoreLocked(); err != nil {
		s.store.Invites[inv.ID] = prevInv
		delete(s.store.People, username)
		s.mu.Unlock()
		return nil, nil, err
	}
	s.mu.Unlock()

	if s.auth != nil {
		_ = s.auth.AdoptPasswordUser(username, rec.PasswordHash)
	}
	if s.connect != nil {
		s.connect.NoteAccount(username)
	}
	var pair *TokenPair
	if s.auth != nil {
		pair, err = s.auth.LoginSSO(ctx, username)
		if err != nil {
			return nil, s.personSummary(username), ErrSetupSignIn
		}
	}
	return pair, s.personSummary(username), nil
}

// ShareWithPerson creates or updates direct access for another BoxBox user on a file or folder.
func (s *PeopleService) ShareWithPerson(ctx context.Context, sender, virtualPath, recipient string, level model.GrantLevel, customCaps *model.GrantCapabilities) (*model.DirectShareRecord, error) {
	clean := model.NormalizeGrantPath(virtualPath)
	if clean == "" || IsTrashReservedPath(clean) {
		return nil, ErrInvalidGrantInput
	}
	if recipient == "" || recipient == sender {
		return nil, ErrInvalidGrantInput
	}

	m := newMounts(s.fs, s.mounts.EffectiveMounts)
	mp, realPath, err := m.resolve(clean, readExisting)
	if err != nil {
		return nil, err
	}
	if err := s.CheckPath(ctx, sender, clean, realPath, ActionShare); err != nil {
		return nil, err
	}
	info, err := s.fs.Stat(realPath)
	if err != nil {
		return nil, err
	}

	if level != model.GrantLevelEdit {
		level = model.GrantLevelView
	}
	caps := model.CapabilitiesForLevel(level)
	if customCaps != nil {
		caps = *customCaps
		caps.View = true
	}
	status, _ := s.mounts.probePathStatus(realPath, mp.ReadOnly)
	readOnly := mp.ReadOnly || status == model.MountStatusReadOnly
	if readOnly {
		caps = caps.CapReadOnly()
	}
	// Cap by sender's own effective capabilities.
	if senderCaps, ok := s.EffectiveCapabilities(sender, clean, readOnly); ok {
		caps = intersectCaps(caps, senderCaps)
	}

	s.mu.Lock()
	if !s.accountExistsLocked(recipient) {
		s.mu.Unlock()
		return nil, ErrPersonNotFound
	}
	now := s.now().UTC()
	var record model.DirectShareRecord
	foundID := ""
	for id, existing := range s.store.DirectShares {
		if existing.Path == clean && existing.Recipient == recipient {
			foundID = id
			record = existing
			break
		}
	}
	if foundID == "" {
		record = model.DirectShareRecord{
			ID:        uuid.New().String(),
			Path:      clean,
			Name:      info.Name(),
			IsDir:     info.IsDir(),
			Recipient: recipient,
			GrantedBy: sender,
			CreatedAt: now,
		}
	}
	record.Name = info.Name()
	record.IsDir = info.IsDir()
	record.Level = caps.EffectiveLevel()
	record.Capabilities = caps
	record.Available = true
	record.UpdatedAt = now

	prevShares := maps.Clone(s.store.DirectShares)
	s.store.DirectShares[record.ID] = record
	if err := s.saveStoreLocked(); err != nil {
		s.store.DirectShares = prevShares
		s.mu.Unlock()
		return nil, err
	}
	s.mu.Unlock()

	if s.hub != nil {
		s.hub.NotifyAccessChanged(recipient)
	}
	return &record, nil
}

// UpdateDirectShare modifies the access level of an existing direct person share.
func (s *PeopleService) UpdateDirectShare(ctx context.Context, actor, id string, level model.GrantLevel, customCaps *model.GrantCapabilities) (*model.DirectShareRecord, error) {
	s.mu.RLock()
	existing, ok := s.store.DirectShares[id]
	s.mu.RUnlock()
	if !ok {
		return nil, ErrDirectShareNotFound
	}
	if !s.IsOwner(actor) && existing.GrantedBy != actor {
		return nil, ErrPermissionDenied
	}
	return s.ShareWithPerson(ctx, existing.GrantedBy, existing.Path, existing.Recipient, level, customCaps)
}

// RevokeDirectShare removes direct shared access immediately and notifies the recipient.
func (s *PeopleService) RevokeDirectShare(ctx context.Context, actor, id string) error {
	s.mu.Lock()
	existing, ok := s.store.DirectShares[id]
	if !ok {
		s.mu.Unlock()
		return ErrDirectShareNotFound
	}
	if !s.isOwnerLocked(actor) && existing.GrantedBy != actor && existing.Recipient != actor {
		s.mu.Unlock()
		return ErrPermissionDenied
	}
	delete(s.store.DirectShares, id)
	if err := s.saveStoreLocked(); err != nil {
		s.store.DirectShares[id] = existing
		s.mu.Unlock()
		return err
	}
	s.mu.Unlock()

	if s.hub != nil {
		s.hub.NotifyAccessChanged(existing.Recipient)
	}
	return nil
}

// ListDirectSharesForPath lists all active person recipients for a given path (for Share -> People).
func (s *PeopleService) ListDirectSharesForPath(ctx context.Context, actor, virtualPath string) ([]model.DirectShareRecord, error) {
	clean := model.NormalizeGrantPath(virtualPath)
	m := newMounts(s.fs, s.mounts.EffectiveMounts)
	_, realPath, err := m.resolve(clean, readExisting)
	if err != nil {
		return nil, err
	}
	if err := s.CheckPath(ctx, actor, clean, realPath, ActionView); err != nil {
		return nil, err
	}

	s.mu.RLock()
	defer s.mu.RUnlock()
	out := make([]model.DirectShareRecord, 0)
	for _, rec := range s.store.DirectShares {
		if rec.Path != clean {
			continue
		}
		if !s.isOwnerLocked(actor) && rec.GrantedBy != actor {
			continue
		}
		out = append(out, rec)
	}
	slices.SortFunc(out, func(a, b model.DirectShareRecord) int {
		return strings.Compare(a.Recipient, b.Recipient)
	})
	return out, nil
}

// ListSharedWithMe returns items directly shared with username, verifying live availability.
func (s *PeopleService) ListSharedWithMe(ctx context.Context, username string) []model.DirectShareRecord {
	s.mu.RLock()
	raw := make([]model.DirectShareRecord, 0)
	for _, rec := range s.store.DirectShares {
		if rec.Recipient == username {
			raw = append(raw, rec)
		}
	}
	s.mu.RUnlock()

	m := newMounts(s.fs, s.mounts.EffectiveMounts)
	out := make([]model.DirectShareRecord, 0, len(raw))
	for _, rec := range raw {
		mp, realPath, err := m.resolve(rec.Path, readExisting)
		senderCaps, senderOK := s.effectiveCapabilitiesWithRealPathForSender(rec.GrantedBy, rec.Path, realPath, username)
		if !senderOK {
			continue
		}
		rec.Capabilities = intersectCaps(rec.Capabilities, senderCaps)
		if !rec.Capabilities.View && !rec.Capabilities.Download && !rec.Capabilities.CanWrite() {
			continue
		}
		if err != nil {
			rec.Available = false
		} else {
			rec.Available = true
			if mp.ReadOnly || !isDirectoryWritable(filepath.Dir(realPath)) {
				rec.Capabilities = rec.Capabilities.CapReadOnly()
			}
		}
		rec.Level = rec.Capabilities.EffectiveLevel()
		out = append(out, rec)
	}
	slices.SortFunc(out, func(a, b model.DirectShareRecord) int {
		return b.UpdatedAt.Compare(a.UpdatedAt)
	})
	return out
}

// Until an owner is confirmed, existing accounts keep their file access only.
func legacyFileAccess(mig model.OwnerMigrationStatus, username string) bool {
	return username != "" && mig.Required && (mig.VerifiedOwner == username || slices.Contains(mig.Candidates, username))
}

// MyAccess returns the effective folder/file rights for username and their source.
func (s *PeopleService) MyAccess(ctx context.Context, username string) []model.EffectiveAccessEntry {
	effectiveMounts := s.mounts.EffectiveMounts()
	owner := s.IsOwner(username)
	if owner || legacyFileAccess(s.OwnerMigrationStatus(), username) {
		source := "Owner"
		if !owner {
			source = "Legacy account"
		}
		out := make([]model.EffectiveAccessEntry, 0, len(effectiveMounts))
		for _, mp := range effectiveMounts {
			status, reason := s.mounts.probePathStatus(mp.Path, mp.ReadOnly)
			caps := model.CapabilitiesForLevel(model.GrantLevelEdit)
			readOnlyReason := ""
			if mp.ReadOnly || status == model.MountStatusReadOnly {
				caps = caps.CapReadOnly()
				readOnlyReason = reason
			}
			out = append(out, model.EffectiveAccessEntry{
				Path:           mp.Name,
				MountName:      mp.Name,
				Name:           mp.Name,
				IsDir:          true,
				Level:          caps.EffectiveLevel(),
				Capabilities:   caps,
				Source:         source,
				Available:      status != model.MountStatusUnavailable && status != model.MountStatusPermissionDenied,
				ReadOnlyReason: readOnlyReason,
			})
		}
		return out
	}

	s.mu.RLock()
	rec := s.store.People[username]
	grants := model.CloneGrants(rec.Grants)
	direct := make([]model.DirectShareRecord, 0)
	for _, ds := range s.store.DirectShares {
		if ds.Recipient == username {
			direct = append(direct, ds)
		}
	}
	s.mu.RUnlock()

	m := newMounts(s.fs, s.mounts.EffectiveMounts)
	out := make([]model.EffectiveAccessEntry, 0, len(grants)+len(direct))
	for _, g := range grants {
		mp, realPath, err := m.resolve(g.Path, readExisting)
		avail := err == nil
		caps := g.Capabilities
		readOnlyReason := ""
		mountName := strings.Split(g.Path, "/")[0]
		if avail {
			mountName = mp.Name
			status, reason := s.mounts.probePathStatus(realPath, mp.ReadOnly)
			if status == model.MountStatusUnavailable || status == model.MountStatusPermissionDenied {
				avail = false
				readOnlyReason = reason
			} else if mp.ReadOnly || status == model.MountStatusReadOnly {
				caps = caps.CapReadOnly()
				readOnlyReason = reason
			}
		}
		out = append(out, model.EffectiveAccessEntry{
			Path:           g.Path,
			MountName:      mountName,
			Name:           filepath.Base(g.Path),
			IsDir:          true,
			Level:          caps.EffectiveLevel(),
			Capabilities:   caps,
			Source:         "Folder grant",
			GrantedBy:      g.GrantedBy,
			Available:      avail,
			ReadOnlyReason: readOnlyReason,
		})
	}
	for _, ds := range direct {
		mp, realPath, err := m.resolve(ds.Path, readExisting)
		senderCaps, senderOK := s.effectiveCapabilitiesWithRealPathForSender(ds.GrantedBy, ds.Path, realPath, username)
		if !senderOK {
			continue
		}
		avail := err == nil
		caps := intersectCaps(ds.Capabilities, senderCaps)
		if !caps.View && !caps.Download && !caps.CanWrite() {
			continue
		}
		readOnlyReason := ""
		mountName := strings.Split(ds.Path, "/")[0]
		if avail {
			mountName = mp.Name
			if mp.ReadOnly {
				caps = caps.CapReadOnly()
				readOnlyReason = "Mount is read-only."
			}
		}
		out = append(out, model.EffectiveAccessEntry{
			Path:           ds.Path,
			MountName:      mountName,
			Name:           ds.Name,
			IsDir:          ds.IsDir,
			Level:          caps.EffectiveLevel(),
			Capabilities:   caps,
			Source:         "Shared with me",
			GrantedBy:      ds.GrantedBy,
			Available:      avail,
			ReadOnlyReason: readOnlyReason,
		})
	}
	return out
}

// CheckPath implements Authorizer: verifies username can perform action on virtualPath/realPath.
func (s *PeopleService) CheckPath(ctx context.Context, username, virtualPath, realPath string, action AccessAction) error {
	if IsTrashReservedPath(virtualPath) || IsTrashReservedPath(realPath) {
		return ErrPathNotFound
	}
	if s.devMode {
		return nil
	}
	if username == "" {
		return ErrPermissionDenied
	}
	if s.IsOwner(username) || legacyFileAccess(s.OwnerMigrationStatus(), username) {
		return nil
	}

	clean := model.NormalizeGrantPath(virtualPath)
	if clean == "" {
		return ErrPermissionDenied
	}

	caps, ok := s.effectiveCapabilitiesWithRealPath(username, clean, realPath, false)
	if !ok {
		return ErrPermissionDenied
	}
	switch action {
	case ActionView:
		if caps.View {
			return nil
		}
	case ActionDownload:
		if caps.Download || caps.View {
			return nil
		}
	case ActionUpload:
		if caps.Upload {
			return nil
		}
	case ActionEdit:
		if caps.Edit {
			return nil
		}
	case ActionDelete:
		if caps.Delete {
			return nil
		}
	case ActionManage, ActionShare:
		if caps.Manage {
			return nil
		}
	}
	return ErrPermissionDenied
}

// CanSeePath implements Authorizer for filtering listings/search results.
func (s *PeopleService) CanSeePath(username, virtualPath string) bool {
	if IsTrashReservedPath(virtualPath) {
		return false
	}
	if s.devMode || s.IsOwner(username) || legacyFileAccess(s.OwnerMigrationStatus(), username) {
		return true
	}

	_, ok := s.EffectiveCapabilities(username, virtualPath, false)
	return ok
}

// FilterMounts implements Authorizer: owners see all authorized mounts; members see ONLY their granted folders/roots.
func (s *PeopleService) FilterMounts(username string, all []model.MountPoint) []model.MountPoint {
	if s.devMode || s.IsOwner(username) {
		return all
	}
	s.mu.RLock()
	if legacyFileAccess(s.ownerMigrationLocked(), username) {
		s.mu.RUnlock()
		return all
	}
	rec := s.store.People[username]
	grants := model.CloneGrants(rec.Grants)
	s.mu.RUnlock()

	if len(grants) == 0 {
		return []model.MountPoint{}
	}

	m := newMounts(s.fs, func() []model.MountPoint { return all })
	out := make([]model.MountPoint, 0, len(grants))
	seen := make(map[string]struct{}, len(grants))
	for _, g := range grants {
		clean := model.NormalizeGrantPath(g.Path)
		if clean == "" {
			continue
		}
		if _, dup := seen[clean]; dup {
			continue
		}
		mp, realPath, err := m.resolve(clean, readExisting)
		if err != nil {
			continue
		}
		seen[clean] = struct{}{}
		readOnly := mp.ReadOnly || !g.Capabilities.CanWrite()
		kind := mp.Kind
		if kind == "" {
			kind = model.MountKindDrive
		}
		out = append(out, model.MountPoint{
			Name:     clean,
			Path:     realPath,
			ReadOnly: readOnly,
			Kind:     kind,
		})
	}
	return out
}

// EffectiveCapabilities implements Authorizer.
func (s *PeopleService) EffectiveCapabilities(username, virtualPath string, readOnly bool) (model.GrantCapabilities, bool) {
	return s.effectiveCapabilitiesWithRealPath(username, virtualPath, "", readOnly)
}

// VisibleRoots implements Authorizer.
func (s *PeopleService) VisibleRoots(username string) (bool, []string) {
	if s.devMode || s.IsOwner(username) {
		return true, nil
	}
	s.mu.RLock()
	defer s.mu.RUnlock()
	if legacyFileAccess(s.ownerMigrationLocked(), username) {
		return true, nil
	}
	seen := map[string]struct{}{}
	var roots []string
	add := func(path string) {
		if clean := model.NormalizeGrantPath(path); clean != "" {
			if _, dup := seen[clean]; !dup {
				seen[clean] = struct{}{}
				roots = append(roots, clean)
			}
		}
	}
	for _, g := range s.store.People[username].Grants {
		if g.Capabilities.View || g.Capabilities.Download {
			add(g.Path)
		}
	}
	for _, rec := range s.store.DirectShares {
		if rec.Recipient == username {
			add(rec.Path)
		}
	}
	return false, roots
}

type resolvedBoundary struct {
	realPath string
	ok       bool
}

type memoCapResult struct {
	caps model.GrantCapabilities
	ok   bool
}

// capCheckState snapshots grants and direct shares once per authorization check and memoizes
// resolved grant boundaries and sender capability evaluations so reshare DAGs stay linear.
type capCheckState struct {
	clean       string
	absTarget   string
	m           *mounts
	mig         model.OwnerMigrationStatus
	grantsByUsr map[string][]model.FolderGrant
	directByRec map[string][]model.DirectShareRecord
	accounts    map[string]struct{}
	owners      map[string]struct{}
	resolved    map[string]resolvedBoundary
	memo        map[string]memoCapResult
}

func (s *PeopleService) newCapCheckState(clean, absTarget string) *capCheckState {
	s.mu.RLock()
	mig := s.ownerMigrationLocked()
	accounts := make(map[string]struct{}, len(s.declarativeUsers)+len(s.ssoUsers)+len(s.store.People))
	for u := range s.declarativeUsers {
		accounts[u] = struct{}{}
	}
	for u := range s.ssoUsers {
		accounts[u] = struct{}{}
	}
	for u := range s.store.People {
		accounts[u] = struct{}{}
	}
	owners := make(map[string]struct{})
	for u := range accounts {
		if s.isOwnerLocked(u) {
			owners[u] = struct{}{}
		}
	}
	grantsByUsr := make(map[string][]model.FolderGrant, len(s.store.People))
	for u, rec := range s.store.People {
		if len(rec.Grants) > 0 {
			grantsByUsr[u] = model.CloneGrants(rec.Grants)
		}
	}
	directByRec := make(map[string][]model.DirectShareRecord)
	for _, ds := range s.store.DirectShares {
		directByRec[ds.Recipient] = append(directByRec[ds.Recipient], ds)
	}
	s.mu.RUnlock()

	return &capCheckState{
		clean:       clean,
		absTarget:   absTarget,
		m:           newMounts(s.fs, s.mounts.EffectiveMounts),
		mig:         mig,
		grantsByUsr: grantsByUsr,
		directByRec: directByRec,
		accounts:    accounts,
		owners:      owners,
		resolved:    make(map[string]resolvedBoundary),
		memo:        make(map[string]memoCapResult),
	}
}

func (st *capCheckState) resolveBoundary(grantPath string) (string, bool) {
	if cached, ok := st.resolved[grantPath]; ok {
		return cached.realPath, cached.ok
	}
	realPath, ok := st.m.resolveGrantBoundary(grantPath)
	st.resolved[grantPath] = resolvedBoundary{realPath: realPath, ok: ok}
	return realPath, ok
}

func (s *PeopleService) effectiveCapabilitiesWithRealPath(username, virtualPath, realPath string, readOnly bool) (model.GrantCapabilities, bool) {
	clean := model.NormalizeGrantPath(virtualPath)
	if username == "" {
		return model.GrantCapabilities{}, false
	}
	if s.devMode || s.IsOwner(username) {
		caps := model.CapabilitiesForLevel(model.GrantLevelEdit)
		if readOnly {
			caps = caps.CapReadOnly()
		}
		return caps, true
	}
	if clean == "" {
		return model.GrantCapabilities{}, false
	}
	absTarget := ""
	if realPath != "" {
		var err error
		absTarget, err = filepath.Abs(realPath)
		if err != nil {
			return model.GrantCapabilities{}, false
		}
	}
	st := s.newCapCheckState(clean, absTarget)
	caps, ok, _ := s.evalCapabilities(st, username, nil)
	if !ok {
		return model.GrantCapabilities{}, false
	}
	if readOnly {
		caps = caps.CapReadOnly()
	}
	return caps, true
}

func (s *PeopleService) effectiveCapabilitiesWithRealPathForSender(sender, virtualPath, realPath, excludeRecipient string) (model.GrantCapabilities, bool) {
	clean := model.NormalizeGrantPath(virtualPath)
	if sender == "" || clean == "" {
		return model.GrantCapabilities{}, false
	}
	absTarget := ""
	if realPath != "" {
		var err error
		absTarget, err = filepath.Abs(realPath)
		if err != nil {
			return model.GrantCapabilities{}, false
		}
	}
	st := s.newCapCheckState(clean, absTarget)
	visited := map[string]struct{}{excludeRecipient: {}}
	caps, ok, _ := s.evalCapabilities(st, sender, visited)
	return caps, ok
}

func (s *PeopleService) evalCapabilities(st *capCheckState, username string, visited map[string]struct{}) (model.GrantCapabilities, bool, bool) {
	if username == "" {
		return model.GrantCapabilities{}, false, false
	}
	if s.devMode {
		return model.CapabilitiesForLevel(model.GrantLevelEdit), true, false
	}
	if _, isOwner := st.owners[username]; isOwner {
		return model.CapabilitiesForLevel(model.GrantLevelEdit), true, false
	}
	if legacyFileAccess(st.mig, username) {
		return model.CapabilitiesForLevel(model.GrantLevelEdit), true, false
	}
	if _, exists := st.accounts[username]; !exists {
		return model.GrantCapabilities{}, false, false
	}
	if cached, ok := st.memo[username]; ok {
		return cached.caps, cached.ok, false
	}

	var merged model.GrantCapabilities
	matched := false
	hitCycle := false

	// Check folder grants (covering self + descendants). When absTarget is supplied,
	// capabilities from a grant apply only when absTarget truly lives inside that same grant's root.
	for _, g := range st.grantsByUsr[username] {
		if !model.PathCovers(g.Path, st.clean) {
			continue
		}
		if st.absTarget != "" {
			grantReal, ok := st.resolveBoundary(g.Path)
			if !ok || !pathWithinRoot(grantReal, st.absTarget) {
				continue
			}
		}
		merged = merged.Merge(g.Capabilities)
		matched = true
	}

	// Check direct shares, re-checking each distinct sender at most once per evaluation.
	var nextVisited map[string]struct{}
	localSenders := make(map[string]memoCapResult)
	for _, ds := range st.directByRec[username] {
		if ds.IsDir {
			if !model.PathCovers(ds.Path, st.clean) {
				continue
			}
		} else if model.NormalizeGrantPath(ds.Path) != st.clean {
			continue
		}
		if st.absTarget != "" {
			shareReal, ok := st.resolveBoundary(ds.Path)
			if !ok {
				continue
			}
			if ds.IsDir && !pathWithinRoot(shareReal, st.absTarget) {
				continue
			}
			if !ds.IsDir && shareReal != st.absTarget {
				continue
			}
		}
		if ds.GrantedBy == "" {
			continue
		}
		if _, seen := visited[ds.GrantedBy]; seen || ds.GrantedBy == username {
			hitCycle = true
			continue
		}
		senderRes, evaluated := localSenders[ds.GrantedBy]
		if !evaluated {
			if nextVisited == nil {
				nextVisited = make(map[string]struct{}, len(visited)+1)
				for k := range visited {
					nextVisited[k] = struct{}{}
				}
				nextVisited[username] = struct{}{}
			}
			sc, sok, scycle := s.evalCapabilities(st, ds.GrantedBy, nextVisited)
			if scycle {
				hitCycle = true
			}
			senderRes = memoCapResult{caps: sc, ok: sok}
			localSenders[ds.GrantedBy] = senderRes
		}
		if !senderRes.ok {
			continue
		}
		effectiveDS := intersectCaps(ds.Capabilities, senderRes.caps)
		if !effectiveDS.View && !effectiveDS.Download && !effectiveDS.CanWrite() {
			continue
		}
		merged = merged.Merge(effectiveDS)
		matched = true
	}

	if !hitCycle {
		st.memo[username] = memoCapResult{caps: merged, ok: matched}
	}
	return merged, matched, hitCycle
}

func intersectCaps(a, b model.GrantCapabilities) model.GrantCapabilities {
	return model.GrantCapabilities{
		View:     a.View && b.View,
		Download: a.Download && b.Download,
		Upload:   a.Upload && b.Upload,
		Edit:     a.Edit && b.Edit,
		Delete:   a.Delete && b.Delete,
		Manage:   a.Manage && b.Manage,
	}
}

func computeGrantDiff(before, after []model.FolderGrant) model.GrantDiff {
	beforeMap := make(map[string]model.FolderGrant, len(before))
	for _, g := range before {
		beforeMap[model.NormalizeGrantPath(g.Path)] = g
	}
	afterMap := make(map[string]model.FolderGrant, len(after))
	for _, g := range after {
		afterMap[model.NormalizeGrantPath(g.Path)] = g
	}
	diff := model.GrantDiff{
		Removed: make([]model.FolderGrant, 0),
		Reduced: make([]model.FolderGrant, 0),
		Added:   make([]model.FolderGrant, 0),
	}
	for p, bg := range beforeMap {
		ag, exists := afterMap[p]
		if !exists {
			diff.Removed = append(diff.Removed, bg)
		} else if bg.Capabilities.CanWrite() && !ag.Capabilities.CanWrite() {
			diff.Reduced = append(diff.Reduced, ag)
		}
	}
	for p, ag := range afterMap {
		if _, exists := beforeMap[p]; !exists {
			diff.Added = append(diff.Added, ag)
		}
	}
	return diff
}

func (s *PeopleService) personSummary(username string) *model.PersonSummary {
	s.mu.RLock()
	defer s.mu.RUnlock()
	_, inDeclPass := s.declarativeUsers[username]
	_, inSSO := s.ssoUsers[username]
	guiRec := s.store.People[username]
	src := model.ConfigSourceGUI
	if ds, ok := s.declarativeSrc[username]; ok {
		src = ds
	} else if inDeclPass || inSSO {
		src = model.ConfigSourceYAML
	}
	role := s.roleLocked(username)
	roleSrc := model.ConfigSourceGUI
	if _, ok := s.declarativeOwner[username]; ok {
		roleSrc = s.ownerSource
		if roleSrc == "" {
			roleSrc = model.ConfigSourceYAML
		}
	}
	_, nasMapped := s.nasIdentities[username]
	return &model.PersonSummary{
		Username:    username,
		DisplayName: s.displayNameLocked(username),
		Avatar:      guiRec.Avatar,
		Role:        role,
		Source:      src,
		RoleSource:  roleSrc,
		Locked:      src == model.ConfigSourceYAML || src == model.ConfigSourceEnv,
		ConfigHint:  s.userConfigHint(src, username),
		HasPassword: inDeclPass || guiRec.PasswordHash != "",
		SSOOnly:     inSSO && !inDeclPass && guiRec.PasswordHash == "",
		NASMapped:   nasMapped,
		Grants:      model.CloneGrants(guiRec.Grants),
		CreatedAt:   guiRec.CreatedAt,
	}
}

func (s *PeopleService) accountExistsLocked(username string) bool {
	if username == "" {
		return false
	}
	if _, ok := s.declarativeUsers[username]; ok {
		return true
	}
	if _, ok := s.ssoUsers[username]; ok {
		return true
	}
	if s.declarativeSrc[username] == model.ConfigSourceSetup {
		return true
	}
	rec, ok := s.store.People[username]
	return ok && rec.PasswordHash != ""
}

func (s *PeopleService) allAccountNamesLocked() []string {
	set := make(map[string]struct{})
	for u := range s.declarativeUsers {
		set[u] = struct{}{}
	}
	for u := range s.ssoUsers {
		set[u] = struct{}{}
	}
	for u, src := range s.declarativeSrc {
		if src == model.ConfigSourceSetup {
			set[u] = struct{}{}
		}
	}
	for u, rec := range s.store.People {
		if rec.PasswordHash != "" {
			set[u] = struct{}{}
		}
	}
	names := make([]string, 0, len(set))
	for u := range set {
		names = append(names, u)
	}
	slices.Sort(names)
	return names
}

func (s *PeopleService) roleLocked(username string) model.Role {
	if s.isOwnerLocked(username) {
		return model.RoleOwner
	}
	return model.RoleMember
}

func (s *PeopleService) displayNameLocked(username string) string {
	if rec, ok := s.store.People[username]; ok && strings.TrimSpace(rec.DisplayName) != "" {
		return rec.DisplayName
	}
	return username
}

func (s *PeopleService) ownerCountLocked() int {
	count := 0
	for _, u := range s.allAccountNamesLocked() {
		if s.isOwnerLocked(u) {
			count++
		}
	}
	return count
}

func (s *PeopleService) userConfigHint(src model.ConfigSource, username string) string {
	switch src {
	case model.ConfigSourceYAML:
		if s.configFile != "" {
			return fmt.Sprintf("Managed by YAML. Edit users.%s in %s.", username, s.configFile)
		}
		return fmt.Sprintf("Managed by YAML. Edit users.%s in config.yaml.", username)
	case model.ConfigSourceEnv:
		return fmt.Sprintf("Managed by environment. Edit BOXBOX_USERS_%s in your deployment environment.", username)
	default:
		return ""
	}
}

func (s *PeopleService) findInviteByTokenLocked(token string) (inviteRecord, bool) {
	if utf8.RuneCountInString(token) < 16 {
		return inviteRecord{}, false
	}
	hash := hashInviteToken(token)
	for _, inv := range s.store.Invites {
		if subtle.ConstantTimeCompare([]byte(hash), []byte(inv.TokenHash)) == 1 {
			return inv, true
		}
	}
	return inviteRecord{}, false
}

func effectiveInviteStatus(inv inviteRecord, now time.Time) model.InviteStatus {
	if inv.Status == model.InviteStatusPending && !now.Before(inv.ExpiresAt) {
		return model.InviteStatusExpired
	}
	return inv.Status
}

func inviteSummary(inv inviteRecord, now time.Time) model.InviteSummary {
	return model.InviteSummary{
		ID:          inv.ID,
		Username:    inv.Username,
		DisplayName: inv.DisplayName,
		Role:        inv.Role,
		Grants:      model.CloneGrants(inv.Grants),
		CreatedBy:   inv.CreatedBy,
		CreatedAt:   inv.CreatedAt,
		ExpiresAt:   inv.ExpiresAt,
		Status:      effectiveInviteStatus(inv, now),
	}
}

func hashInviteToken(token string) string {
	sum := sha256.Sum256([]byte(token))
	return hex.EncodeToString(sum[:])
}

func (s *PeopleService) loadStoreLocked() error {
	info, err := s.fs.Lstat(s.storePath)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("inspect people store: %w", err)
	}
	if !info.Mode().IsRegular() {
		return errors.New("people store is not a regular file")
	}
	f, err := s.fs.Open(s.storePath)
	if err != nil {
		return fmt.Errorf("open people store: %w", err)
	}
	defer f.Close()
	var data peopleStoreData
	if err := json.NewDecoder(f).Decode(&data); err != nil {
		return fmt.Errorf("decode people store: %w", err)
	}
	if data.People == nil {
		data.People = make(map[string]guiPersonRecord)
	}
	if data.Invites == nil {
		data.Invites = make(map[string]inviteRecord)
	}
	if data.DirectShares == nil {
		data.DirectShares = make(map[string]model.DirectShareRecord)
	}
	s.store = data
	return nil
}

func (s *PeopleService) saveStoreLocked() error {
	s.store.Version = 1
	return savePeopleJSON(s.fs, s.storePath, s.store)
}

func savePeopleJSON[T peopleStoreData | model.ProfileArt](fsys filesystem.FS, path string, data T) error {
	dir := filepath.Dir(path)
	if err := fsys.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	tmp := path + ".tmp." + uuid.New().String()
	f, err := fsys.OpenFile(tmp, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return err
	}
	ok := false
	defer func() {
		if !ok {
			_ = fsys.Remove(tmp)
		}
	}()
	if err := json.NewEncoder(f).Encode(data); err != nil {
		_ = f.Close()
		return err
	}
	if err := f.Sync(); err != nil {
		_ = f.Close()
		return err
	}
	if err := f.Close(); err != nil {
		return err
	}
	if err := fsys.Rename(tmp, path); err != nil {
		return err
	}
	ok = true
	_ = syncDirectory(fsys, dir)
	return nil
}
