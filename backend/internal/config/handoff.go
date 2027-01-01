package config

import (
	"encoding/gob"
	"fmt"
	"io"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// Encode writes the loaded configuration for a child process. In NAS mode the
// supervisor reads config.yaml as root and hands the result to the API, which
// runs unprivileged and need not be able to read the file.
func (r *LoadResult) Encode(w io.Writer) error {
	return gob.NewEncoder(w).Encode(r)
}

// Decode reads a configuration written by Encode and validates it again as
// this process. Some checks look at the filesystem, such as whether a mount
// resolves to "/", and root without a DAC override may see less than the API.
func Decode(r io.Reader) (*LoadResult, error) {
	var result LoadResult
	if err := gob.NewDecoder(r).Decode(&result); err != nil {
		return nil, fmt.Errorf("read configuration from the NAS supervisor: %w", err)
	}
	if result.Config == nil {
		return nil, fmt.Errorf("read configuration from the NAS supervisor: no configuration")
	}
	// Only the unprivileged API can read the setup account in its data directory.
	cfg := result.Config
	if cfg.NAS.Enabled() && cfg.NeedsSetup() {
		account, found, err := readAdminAccount(cfg.DataDir)
		if err != nil {
			return nil, err
		}
		if found {
			cfg.Users = map[string]string{account.Username: account.PasswordHash}
			result.SavedAdmin = account.Username
			result.UserSources = map[string]model.ConfigSource{account.Username: model.ConfigSourceSetup}
		}
	}
	if err := cfg.Validate(); err != nil {
		return nil, err
	}
	return &result, nil
}
