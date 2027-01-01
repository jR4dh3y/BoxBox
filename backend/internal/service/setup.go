package service

import (
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/subtle"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"unicode/utf8"
	"uuid"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/rs/zerolog/log"
	"golang.org/x/crypto/bcrypt"
)

const (
	minSetupPassword = 8
	minSetupToken    = 16
	maxSetupPassword = 72 // bcrypt ignores bytes past this
)

// Setup failures the HTTP layer maps to status codes.
var (
	ErrSetupComplete = errors.New("setup is already complete")
	ErrSetupToken    = errors.New("setup token is incorrect")
	ErrSetupUsername = errors.New("username is invalid")
	ErrSetupPassword = errors.New("password is invalid")
	ErrSetupConfirm  = errors.New("passwords do not match")
	ErrSetupStorage  = errors.New("setup could not be saved")
	ErrSetupSignIn   = errors.New("setup account was saved but sign-in failed")
)

// SetupTokenFromEnvironment returns the token first-run setup requires:
// BOXBOX_SETUP_TOKEN when set, otherwise a random one the caller must log, so
// claiming a fresh server needs its log or its environment, not just its port.
func SetupTokenFromEnvironment() (token string, generated bool, err error) {
	if configured := strings.TrimSpace(os.Getenv("BOXBOX_SETUP_TOKEN")); configured != "" {
		if utf8.RuneCountInString(configured) < minSetupToken {
			return "", false, fmt.Errorf("BOXBOX_SETUP_TOKEN must be at least %d characters; unset it to get a random token in the log", minSetupToken)
		}
		return configured, false, nil
	}
	var buf [16]byte
	if _, err := rand.Read(buf[:]); err != nil {
		return "", false, fmt.Errorf("generate setup token: %w", err)
	}
	return hex.EncodeToString(buf[:]), true, nil
}

// Setup is the one-time first-run account creation.
type Setup struct {
	fs        filesystem.FS
	path      string
	auth      AuthService
	onAccount func(username, avatar string)
	token     string
	done      atomic.Bool
	mu        sync.Mutex
}

// NewSetup prepares first-run account creation. dataDir is the server's data
// directory. Every request must carry token.
func NewSetup(fsys filesystem.FS, dataDir string, auth AuthService, token string, onAccount func(username, avatar string)) *Setup {
	if dataDir == "" {
		dataDir = config.DefaultDataDir
	}
	return &Setup{
		fs:        fsys,
		path:      filepath.Join(dataDir, config.AdminAccountFileName),
		auth:      auth,
		onAccount: onAccount,
		token:     token,
	}
}

// Required reports that setup has not been saved yet.
func (s *Setup) Required() bool {
	return s != nil && !s.done.Load()
}

// TokenRequired reports that the setup request must include the token.
func (s *Setup) TokenRequired() bool {
	return s != nil && s.token != ""
}

// Complete hashes the password, stores the account once, and signs that user in.
// A second call, including one that races the first, returns ErrSetupComplete.
func (s *Setup) Complete(ctx context.Context, username, password, confirm, token, avatar string) (*TokenPair, error) {
	if s == nil || !s.Required() {
		return nil, ErrSetupComplete
	}
	if err := validateSetupAccount(username, password, confirm); err != nil {
		return nil, err
	}
	if !ValidAvatarPreset(avatar) {
		return nil, ErrInvalidProfile
	}
	if err := s.checkToken(token); err != nil {
		return nil, err
	}

	s.mu.Lock()
	defer s.mu.Unlock()
	if s.done.Load() {
		return nil, ErrSetupComplete
	}
	if _, err := s.fs.Lstat(s.path); err == nil {
		s.done.Store(true)
		return nil, ErrSetupComplete
	} else if !errors.Is(err, os.ErrNotExist) {
		log.Error().Err(err).Msg("Could not inspect the setup account")
		return nil, ErrSetupStorage
	}

	hash, err := bcrypt.GenerateFromPassword([]byte(password), bcrypt.DefaultCost)
	if err != nil {
		log.Error().Err(err).Msg("Could not hash the setup password")
		return nil, ErrSetupStorage
	}
	account := model.AdminAccount{
		Username:     username,
		PasswordHash: string(hash),
	}
	if err := s.publish(account); err != nil {
		if errors.Is(err, fs.ErrExist) {
			s.done.Store(true)
			return nil, ErrSetupComplete
		}
		log.Error().Err(err).Msg("Could not save the setup account")
		return nil, ErrSetupStorage
	}
	// The file is the source of truth. Do not accept another password if sign-in fails.
	s.done.Store(true)
	if err := s.auth.AdoptPasswordUser(username, account.PasswordHash); err != nil {
		log.Error().Err(err).Msg("Saved the setup account but could not adopt it")
		return nil, ErrSetupSignIn
	}
	// Register the account before signing in, so a failed session write still
	// leaves pairing and password login working.
	if s.onAccount != nil {
		s.onAccount(username, avatar)
	}
	pair, err := s.auth.LoginSSO(ctx, username)
	if err != nil {
		log.Error().Err(err).Msg("Saved the setup account but could not sign in")
		return nil, ErrSetupSignIn
	}
	return pair, nil
}

func validateSetupAccount(username, password, confirm string) error {
	if !model.ValidUsername(username) {
		return ErrSetupUsername
	}
	if utf8.RuneCountInString(password) < minSetupPassword || len(password) > maxSetupPassword {
		return ErrSetupPassword
	}
	if len(password) != len(confirm) || subtle.ConstantTimeCompare([]byte(password), []byte(confirm)) != 1 {
		return ErrSetupConfirm
	}
	return nil
}

func (s *Setup) checkToken(got string) error {
	sum := sha256.Sum256([]byte(got))
	expected := sha256.Sum256([]byte(s.token))
	if subtle.ConstantTimeCompare(sum[:], expected[:]) != 1 {
		return ErrSetupToken
	}
	return nil
}

func (s *Setup) publish(account model.AdminAccount) error {
	directory := filepath.Dir(s.path)
	if err := s.fs.MkdirAll(directory, 0o700); err != nil {
		return err
	}
	if err := s.fs.Chmod(directory, 0o700); err != nil {
		return err
	}
	if err := syncDirectory(s.fs, directory); err != nil {
		return err
	}
	temporary := s.path + ".tmp." + uuid.New().String()
	file, err := s.fs.OpenFile(temporary, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return err
	}
	published := false
	defer func() {
		if !published {
			_ = s.fs.Remove(temporary)
		}
	}()
	if err := s.fs.Chmod(temporary, 0o600); err != nil {
		_ = file.Close()
		return err
	}
	if err := json.NewEncoder(file).Encode(account); err != nil {
		_ = file.Close()
		return err
	}
	if err := file.Sync(); err != nil {
		_ = file.Close()
		return err
	}
	if err := file.Close(); err != nil {
		return err
	}
	if err := s.fs.RenameNoReplace(temporary, s.path); err != nil {
		return err
	}
	published = true
	// The account is visible now. Failing here would leave a saved account that
	// this process never adopts, so a failed directory sync is only logged.
	if err := syncDirectory(s.fs, directory); err != nil {
		log.Warn().Err(err).Msg("Saved the setup account but could not sync its directory")
	}
	return nil
}
