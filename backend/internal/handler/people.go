package handler

import (
	"errors"
	"net/http"
	"net/url"
	"time"

	"github.com/go-chi/chi/v5"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
	"github.com/jR4dh3y/BoxBox/backend/internal/websocket"
)

// PeopleHandler exposes identity, sessions, people management, invitations, My access, and Shared with me APIs.
type PeopleHandler struct {
	people        *service.PeopleService
	auth          service.AuthService
	connect       *service.ConnectService
	hub           *websocket.Hub
	secureCookies bool
	devMode       bool
}

// NewPeopleHandler builds the v0.7 people, sessions, and direct-sharing handler.
func NewPeopleHandler(people *service.PeopleService, auth service.AuthService, connect *service.ConnectService, hub *websocket.Hub, redirectURL string, devMode bool) *PeopleHandler {
	parsed, err := url.Parse(redirectURL)
	return &PeopleHandler{
		people:        people,
		auth:          auth,
		connect:       connect,
		hub:           hub,
		secureCookies: err == nil && parsed.Scheme == "https",
		devMode:       devMode,
	}
}

// RegisterPublicInviteRoutes mounts unauthenticated invite preview and redemption endpoints.
func (h *PeopleHandler) RegisterPublicInviteRoutes(r chi.Router) {
	r.Get("/{token}", h.InspectInvite)
	r.Post("/{token}/redeem", h.RedeemInvite)
}

// RegisterRoutes mounts authenticated /api/v1/people routes.
func (h *PeopleHandler) RegisterRoutes(r chi.Router) {
	r.Get("/", h.ListPeople)
	r.Post("/", h.CreatePerson)
	r.Post("/validate-grants", h.ValidateGrants)
	r.Post("/migrate-owner", h.MigrateOwner)
	r.Get("/recipients", h.ListShareRecipients)
	r.Get("/my-access", h.MyAccess)
	r.Patch("/{username}", h.UpdatePerson)
	r.Delete("/{username}", h.DeletePerson)
	r.Post("/invites", h.CreateInvite)
	r.Delete("/invites/{id}", h.RevokeInvite)
}

// RegisterSessionRoutes mounts authenticated /api/v1/auth/me and /api/v1/auth/sessions routes.
func (h *PeopleHandler) RegisterSessionRoutes(r chi.Router) {
	r.Get("/me", h.Me)
	r.Get("/sessions", h.ListSessions)
	r.Delete("/sessions/{id}", h.RevokeSession)
}

// RegisterDirectShareRoutes mounts authenticated /api/v1/shares direct people sharing routes.
func (h *PeopleHandler) RegisterDirectShareRoutes(r chi.Router) {
	r.Get("/with-me", h.ListSharedWithMe)
	r.Get("/people", h.ListDirectSharesForPath)
	r.Post("/people", h.ShareWithPerson)
	r.Patch("/people/{id}", h.UpdateDirectShare)
	r.Delete("/people/{id}", h.RevokeDirectShare)
}

// Me returns the active signed-in identity, role, server label, and owner migration state.
// GET /api/v1/auth/me
func (h *PeopleHandler) Me(w http.ResponseWriter, r *http.Request) {
	username := authcontext.Username(r.Context())
	authKind := "session"
	if h.devMode {
		authKind = "dev"
	} else if authcontext.ClientID(r.Context()) != "" {
		authKind = "client"
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, map[string]any{
		"username":       username,
		"displayName":    h.people.DisplayNameOf(username),
		"role":           h.people.RoleOf(username),
		"serverName":     h.people.ServerName(),
		"sessionId":      authcontext.SessionID(r.Context()),
		"clientId":       authcontext.ClientID(r.Context()),
		"authKind":       authKind,
		"isDevelopment":  h.devMode,
		"ownerMigration": h.people.OwnerMigrationStatus(),
	}, http.StatusOK)
}

// ListSessions returns active browser sessions and paired devices for the current user.
// GET /api/v1/auth/sessions
func (h *PeopleHandler) ListSessions(w http.ResponseWriter, r *http.Request) {
	if !authcontext.IsAccountSession(r.Context()) {
		writeError(w, "Session listing requires an interactive account session", model.ErrCodeAccessDenied, http.StatusForbidden)
		return
	}
	username := authcontext.Username(r.Context())
	currentSession := authcontext.SessionID(r.Context())
	sessions := h.auth.ListSessions(username, currentSession)
	if sessions == nil {
		sessions = []model.SessionInfo{}
	}
	var paired []service.ConnectClient
	if h.connect != nil {
		if clients, err := h.connect.ListClients(username); err == nil {
			paired = clients
		}
	}
	if paired == nil {
		paired = []service.ConnectClient{}
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, map[string]any{
		"sessions":      sessions,
		"pairedDevices": paired,
	}, http.StatusOK)
}

// RevokeSession immediately revokes one browser session and disconnects its WebSocket.
// DELETE /api/v1/auth/sessions/{id}
func (h *PeopleHandler) RevokeSession(w http.ResponseWriter, r *http.Request) {
	if !authcontext.IsAccountSession(r.Context()) {
		writeError(w, "Session revocation requires an interactive account session", model.ErrCodeAccessDenied, http.StatusForbidden)
		return
	}
	username := authcontext.Username(r.Context())
	sessionID := chi.URLParam(r, "id")
	if sessionID == "" {
		writeError(w, "Session ID is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	if err := h.auth.RevokeSession(username, sessionID); err != nil {
		HandleServiceError(w, err)
		return
	}
	if h.hub != nil {
		h.hub.DisconnectSession(sessionID)
	}
	w.WriteHeader(http.StatusNoContent)
}

// ListPeople lists all accounts, invites, migration status, and config conflicts (owner only).
func (h *PeopleHandler) ListPeople(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	people, invites, migration, conflicts, err := h.people.ListPeople(actor)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	if people == nil {
		people = []model.PersonSummary{}
	}
	if invites == nil {
		invites = []model.InviteSummary{}
	}
	if conflicts == nil {
		conflicts = []model.ConfigConflict{}
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, map[string]any{
		"people":         people,
		"invites":        invites,
		"ownerMigration": migration,
		"conflicts":      conflicts,
	}, http.StatusOK)
}

// ListShareRecipients returns people available for Share -> People.
func (h *PeopleHandler) ListShareRecipients(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	writeJSON(w, map[string]any{
		"people": h.people.ListShareRecipients(actor),
	}, http.StatusOK)
}

// MyAccess returns the signed-in user's effective folder/file rights and their source.
func (h *PeopleHandler) MyAccess(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	entries := h.people.MyAccess(r.Context(), actor)
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, map[string]any{
		"username": actor,
		"role":     h.people.RoleOf(actor),
		"entries":  entries,
	}, http.StatusOK)
}

// ValidateGrants checks selected folder grants against live mounts/filesystem permissions.
func (h *PeopleHandler) ValidateGrants(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	if err := h.people.RequireOwner(actor); err != nil {
		HandleServiceError(w, err)
		return
	}
	var req struct {
		Grants []model.GrantInput `json:"grants"`
	}
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	grants, issues := h.people.ValidateGrants(r.Context(), req.Grants)
	if grants == nil {
		grants = []model.FolderGrant{}
	}
	if issues == nil {
		issues = []model.GrantValidationIssue{}
	}
	writeJSON(w, map[string]any{
		"valid":  len(issues) == 0,
		"grants": grants,
		"issues": issues,
	}, http.StatusOK)
}

// MigrateOwner explicitly migrates a verified legacy owner.
func (h *PeopleHandler) MigrateOwner(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	var req struct {
		Username string `json:"username"`
	}
	_ = decodeJSONBody(w, r, &req)
	status, err := h.people.MigrateLegacyOwner(actor, req.Username)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"ownerMigration": status}, http.StatusOK)
}

// CreatePerson creates a new GUI user with credentials and initial folder grants.
func (h *PeopleHandler) CreatePerson(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	var req service.CreatePersonRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	person, err := h.people.CreatePerson(r.Context(), actor, req)
	if err != nil {
		if writeGrantValidationError(w, err) {
			return
		}
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"person": person}, http.StatusCreated)
}

// UpdatePerson edits a person's display name, role, and folder grants.
func (h *PeopleHandler) UpdatePerson(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	username := chi.URLParam(r, "username")
	var req service.UpdatePersonRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	result, err := h.people.UpdatePerson(r.Context(), actor, username, req)
	if err != nil {
		if writeGrantValidationError(w, err) {
			return
		}
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, result, http.StatusOK)
}

// DeletePerson deletes a GUI user and revokes all sessions and paired devices.
func (h *PeopleHandler) DeletePerson(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	username := chi.URLParam(r, "username")
	if err := h.people.DeletePerson(r.Context(), actor, username); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// CreateInvite creates a single-use invite link and returns its raw token once.
func (h *PeopleHandler) CreateInvite(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	var req service.CreateInviteRequest
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	created, err := h.people.CreateInvite(r.Context(), actor, req)
	if err != nil {
		if writeGrantValidationError(w, err) {
			return
		}
		HandleServiceError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, created, http.StatusCreated)
}

// RevokeInvite revokes a pending invitation immediately.
func (h *PeopleHandler) RevokeInvite(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	id := chi.URLParam(r, "id")
	if err := h.people.RevokeInvite(actor, id); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

// InspectInvite returns public invite details (server, grants, expiry) for a recipient.
func (h *PeopleHandler) InspectInvite(w http.ResponseWriter, r *http.Request) {
	token := chi.URLParam(r, "token")
	preview := h.people.InspectInvite(token)
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, preview, http.StatusOK)
}

// RedeemInvite atomically consumes a single-use invite, creates the account, and signs in.
func (h *PeopleHandler) RedeemInvite(w http.ResponseWriter, r *http.Request) {
	if !sameOriginRequest(r) {
		writeError(w, "Cross-origin authentication request rejected", "FORBIDDEN", http.StatusForbidden)
		return
	}
	token := chi.URLParam(r, "token")
	var req struct {
		Username string `json:"username"`
		Password string `json:"password"`
		Confirm  string `json:"confirm"`
	}
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	pair, person, err := h.people.RedeemInvite(r.Context(), token, req.Username, req.Password, req.Confirm)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	if pair != nil {
		setRefreshCookie(w, pair.RefreshToken, pair.RefreshExpiresAt, h.secureCookies || requestIsHTTPS(r))
		writeJSON(w, map[string]any{
			"accessToken": pair.AccessToken,
			"expiresAt":   pair.ExpiresAt.Format(time.RFC3339),
			"person":      person,
		}, http.StatusOK)
		return
	}
	writeJSON(w, map[string]any{"person": person}, http.StatusOK)
}

// ListSharedWithMe returns items directly shared with the current user.
func (h *PeopleHandler) ListSharedWithMe(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	items := h.people.ListSharedWithMe(r.Context(), actor)
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, map[string]any{"items": items}, http.StatusOK)
}

// ListDirectSharesForPath returns current person recipients for a path (Share -> People).
func (h *PeopleHandler) ListDirectSharesForPath(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	path := r.URL.Query().Get("path")
	if path == "" {
		writeError(w, "path query parameter is required", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	items, err := h.people.ListDirectSharesForPath(r.Context(), actor, path)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"shares": items}, http.StatusOK)
}

// ShareWithPerson shares a file or folder directly with another BoxBox user.
func (h *PeopleHandler) ShareWithPerson(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	var req struct {
		Path         string                   `json:"path"`
		Recipient    string                   `json:"recipient"`
		Level        model.GrantLevel         `json:"level"`
		Capabilities *model.GrantCapabilities `json:"capabilities,omitempty"`
	}
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	rec, err := h.people.ShareWithPerson(r.Context(), actor, req.Path, req.Recipient, req.Level, req.Capabilities)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"share": rec}, http.StatusCreated)
}

// UpdateDirectShare updates a person's direct access level on a shared item.
func (h *PeopleHandler) UpdateDirectShare(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	id := chi.URLParam(r, "id")
	var req struct {
		Level        model.GrantLevel         `json:"level"`
		Capabilities *model.GrantCapabilities `json:"capabilities,omitempty"`
	}
	if err := decodeJSONBody(w, r, &req); err != nil {
		writeError(w, "Invalid request body", model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	rec, err := h.people.UpdateDirectShare(r.Context(), actor, id, req.Level, req.Capabilities)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	writeJSON(w, map[string]any{"share": rec}, http.StatusOK)
}

// RevokeDirectShare removes direct shared access immediately.
func (h *PeopleHandler) RevokeDirectShare(w http.ResponseWriter, r *http.Request) {
	actor := authcontext.Username(r.Context())
	id := chi.URLParam(r, "id")
	if err := h.people.RevokeDirectShare(r.Context(), actor, id); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func writeGrantValidationError(w http.ResponseWriter, err error) bool {
	var gve *service.GrantValidationError
	if !errors.As(err, &gve) {
		return false
	}
	writeJSON(w, map[string]any{
		"error":  gve.Error(),
		"code":   model.ErrCodeGrantChanged,
		"issues": gve.Issues,
	}, http.StatusConflict)
	return true
}
