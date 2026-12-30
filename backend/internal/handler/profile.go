package handler

import (
	"net/http"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

func (h *PeopleHandler) GetProfileArt(w http.ResponseWriter, r *http.Request) {
	art, err := h.people.ProfileArt(authcontext.Username(r.Context()))
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "private, no-store")
	writeJSON(w, art, http.StatusOK)
}

func (h *PeopleHandler) SetProfileArt(w http.ResponseWriter, r *http.Request) {
	var art model.ProfileArt
	if err := decodeJSONBody(w, r, &art); err != nil {
		HandleServiceError(w, service.ErrInvalidProfileArt)
		return
	}
	if err := h.people.SetProfileArt(authcontext.Username(r.Context()), art); err != nil {
		HandleServiceError(w, err)
		return
	}
	w.WriteHeader(http.StatusNoContent)
}

func (h *PeopleHandler) UpdateMe(w http.ResponseWriter, r *http.Request) {
	var req struct {
		DisplayName string `json:"displayName"`
	}
	if err := decodeJSONBody(w, r, &req); err != nil {
		HandleServiceError(w, service.ErrInvalidProfile)
		return
	}
	name, err := h.people.UpdateOwnDisplayName(authcontext.Username(r.Context()), req.DisplayName)
	if err != nil {
		HandleServiceError(w, err)
		return
	}
	w.Header().Set("Cache-Control", "no-store")
	writeJSON(w, map[string]string{"displayName": name}, http.StatusOK)
}
