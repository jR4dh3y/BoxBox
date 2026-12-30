package service

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"image/jpeg"
	"io/fs"
	"path/filepath"
	"slices"
	"strings"
	"time"
	"unicode"
	"unicode/utf8"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

var ErrInvalidProfileArt = errors.New("invalid profile photo or cover")

var avatarPresets = []string{
	"cat", "bear", "fox", "bunny", "frog", "panda", "shiba", "koala", "tiger", "wolf", "deer", "otter",
	"owl", "penguin", "duck", "octopus", "axolotl",
	"bot", "astro", "alien", "catbot",
	"dragon", "unicorn", "mushroom",
}

// ValidAvatarPreset reports whether avatar is empty (default) or one of the active built-in presets.
func ValidAvatarPreset(avatar string) bool {
	return avatar == "" || slices.Contains(avatarPresets, avatar)
}

// Keep images out of the account store and login response. A recreated GUI
// account must never inherit its predecessor's pictures, while declarative/SSO
// accounts keep a stable key across later role or metadata edits.
func (s *PeopleService) profilePathLocked(user string) string {
	key := user
	if rec := s.store.People[user]; rec.PasswordHash != "" && !rec.CreatedAt.IsZero() {
		key += "\x00" + rec.CreatedAt.UTC().Format(time.RFC3339Nano)
	}
	return filepath.Join(filepath.Dir(s.storePath), "profiles", fmt.Sprintf("%x.json", sha256.Sum256([]byte(key))))
}

func (s *PeopleService) ProfileArt(user string) (model.ProfileArt, error) {
	s.mu.RLock()
	defer s.mu.RUnlock()
	if !s.devMode && !s.accountExistsLocked(user) {
		return model.ProfileArt{}, ErrPersonNotFound
	}
	var art model.ProfileArt
	data, err := s.fs.ReadFile(s.profilePathLocked(user))
	if errors.Is(err, fs.ErrNotExist) {
		art.Cover.Kind = "default"
		return art, nil
	}
	if err != nil {
		return art, err
	}
	err = json.Unmarshal(data, &art)
	if err == nil && art.Cover.Kind == "emoji" && art.Cover.Color == "" {
		art.Cover.Color = "auto"
	}
	return art, err
}

func (s *PeopleService) SetProfileArt(user string, art model.ProfileArt) error {
	if (art.Photo != "" && !validPhoto(art.Photo, 320, 320)) || !validCover(art.Cover) {
		return ErrInvalidProfileArt
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.devMode && !s.accountExistsLocked(user) {
		return ErrPersonNotFound
	}
	return savePeopleJSON(s.fs, s.profilePathLocked(user), art)
}

// UpdateOwnProfile updates the signed-in user's own display name and/or avatar preset without altering role, grants, or CreatedAt.
func (s *PeopleService) UpdateOwnProfile(user string, displayName, avatar *string) (string, string, error) {
	if displayName == nil && avatar == nil {
		return "", "", ErrInvalidProfile
	}
	var trimmed string
	if displayName != nil {
		trimmed = strings.TrimSpace(*displayName)
		if trimmed == "" || utf8.RuneCountInString(trimmed) > 80 || strings.ContainsFunc(trimmed, unicode.IsControl) {
			return "", "", ErrInvalidProfile
		}
	}
	if avatar != nil && !ValidAvatarPreset(*avatar) {
		return "", "", ErrInvalidProfile
	}
	s.mu.Lock()
	defer s.mu.Unlock()
	if !s.devMode && !s.accountExistsLocked(user) {
		return "", "", ErrPersonNotFound
	}
	prev, existed := s.store.People[user]
	next := prev
	next.Username = user
	if displayName != nil {
		next.DisplayName = trimmed
	} else if next.DisplayName == "" {
		next.DisplayName = user
	}
	if avatar != nil {
		next.Avatar = *avatar
	}
	next.UpdatedAt = s.now().UTC()
	s.store.People[user] = next
	if err := s.saveStoreLocked(); err != nil {
		if existed {
			s.store.People[user] = prev
		} else {
			delete(s.store.People, user)
		}
		return "", "", err
	}
	return next.DisplayName, next.Avatar, nil
}

func validCover(c model.ProfileCover) bool {
	switch c.Kind {
	case "default", "photo":
		if len(c.Emoji) != 0 || c.Layout != "" || c.Size != 0 || c.Color != "" {
			return false
		}
		if c.Kind == "default" {
			return c.Image == ""
		}
		return validPhoto(c.Image, 1440, 600)
	case "emoji":
		if c.Image != "" || len(c.Emoji) < 1 || len(c.Emoji) > 6 || c.Size < 1 || c.Size > 9 ||
			!slices.Contains([]string{"auto", "violet", "rose", "peach", "mint", "night", "original"}, c.Color) ||
			!slices.Contains([]string{"grid", "wave", "scatter", "orbit"}, c.Layout) {
			return false
		}
		for _, glyph := range c.Emoji {
			if len(glyph) > 64 || !strings.ContainsFunc(glyph, unicode.IsSymbol) || strings.ContainsFunc(glyph, unicode.IsControl) {
				return false
			}
		}
		return true
	}
	return false
}

func validPhoto(src string, width, height int) bool {
	encoded, ok := strings.CutPrefix(src, "data:image/jpeg;base64,")
	if !ok {
		return false
	}
	data, err := base64.StdEncoding.DecodeString(encoded)
	if err != nil {
		return false
	}
	cfg, err := jpeg.DecodeConfig(bytes.NewReader(data))
	if err != nil || cfg.Width < 1 || cfg.Height < 1 || cfg.Width > width || cfg.Height > height {
		return false
	}
	_, err = jpeg.Decode(bytes.NewReader(data))
	return err == nil
}
