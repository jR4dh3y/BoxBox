package service

import (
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
	setupTokenLogValue = "log"
	minSetupTokenRunes = 16
	minSetupPassword   = 8
	maxSetupPassword   = 72 // bcrypt ignores bytes past this
)

// Setup failures the HTTP layer maps to status codes.
var (
	ErrSetupComplete  = errors.New("setup is already complete")
	ErrSetupToken     = errors.New("setup token is incorrect")
	ErrSetupUsername  = errors.New("username is invalid")
	ErrSetupPassword  = errors.New("password is invalid")
	ErrSetupConfirm   = errors.New("passwords do not match")
	ErrSetupStorage   = errors.New("setup could not be saved")
	ErrSetupSignIn    = errors.New("setup account was saved but sign-in failed")
	ErrSetupTokenConf = errors.New("setup token configuration is invalid")
)

// SetupToken is the optional gate on first-run setup.
type SetupToken struct {
	Value     string
	Required  bool
	Generated bool
}

// SetupTokenFromEnvironment reads BOXBOX_SETUP_TOKEN.
// Unset or empty leaves setup open. "log" generates a token the process prints
// once and then requires. Any other value is required as given and must be at
// least 16 characters. The configured value is not returned for logging.
func SetupTokenFromEnvironment() (SetupToken, error) {
	raw, set := os.LookupEnv("BOXBOX_SETUP_TOKEN")
	raw = strings.TrimSpace(raw)
	if !set || raw == "" {
		return SetupToken{}, nil
	}
	if raw == setupTokenLogValue {
		token, err := randomSetupToken()
		if err != nil {
			return SetupToken{}, err
		}
		return SetupToken{Value: token, Required: true, Generated: true}, nil
	}
	if utf8.RuneCountInString(raw) < minSetupTokenRunes {
		return SetupToken{}, fmt.Errorf("%w: BOXBOX_SETUP_TOKEN must be at least %d characters, or %q to print a generated token", ErrSetupTokenConf, minSetupTokenRunes, setupTokenLogValue)
	}
	return SetupToken{Value: raw, Required: true}, nil
}

func randomSetupToken() (string, error) {
	var buf [32]byte
	if _, err := rand.Read(buf[:]); err != nil {
		return "", fmt.Errorf("generate setup token: %w", err)
	}
	return hex.EncodeToString(buf[:]), nil
}

// Setup is the one-time first-run account creation.
type Setup struct {
	fs            filesystem.FS
	path          string
	auth          AuthService
	onAccount     func(string)
	token         string
	tokenRequired bool
	done          atomic.Bool
	mu            sync.Mutex
}

// NewSetup prepares first-run account creation. dataDir is the server's data directory.
func NewSetup(fsys filesystem.FS, dataDir string, auth AuthService, token SetupToken, onAccount func(string)) *Setup {
	if dataDir == "" {
		dataDir = config.DefaultDataDir
	}
	return &Setup{
		fs:            fsys,
		path:          filepath.Join(dataDir, config.AdminAccountFileName),
		auth:          auth,
		onAccount:     onAccount,
		token:         token.Value,
		tokenRequired: token.Required,
	}
}

// Required reports that setup has not been saved yet.
func (s *Setup) Required() bool {
	return s != nil && !s.done.Load()
}

// TokenRequired reports that the setup request must include the token.
func (s *Setup) TokenRequired() bool {
	return s != nil && s.tokenRequired
}

// Complete hashes the password, stores the account once, and signs that user in.
// A second call, including one that races the first, returns ErrSetupComplete.
func (s *Setup) Complete(username, password, confirm, token string) (*TokenPair, error) {
	if s == nil || !s.Required() {
		return nil, ErrSetupComplete
	}
	if err := validateSetupAccount(username, password, confirm); err != nil {
		return nil, err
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
		Version:      model.AdminAccountVersion,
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
	pair, err := s.auth.AdoptPasswordUser(username, account.PasswordHash)
	if err != nil {
		log.Error().Err(err).Msg("Saved the setup account but could not sign in")
		return nil, ErrSetupSignIn
	}
	if s.onAccount != nil {
		s.onAccount(username)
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
	if !s.tokenRequired {
		return nil
	}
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
	return syncDirectory(s.fs, directory)
}
