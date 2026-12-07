package config

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// readAdminAccount loads the account first-run setup saved. A missing file is not an error.
func readAdminAccount(dataDir string) (model.AdminAccount, bool, error) {
	data, err := os.ReadFile(filepath.Join(dataDir, AdminAccountFileName))
	if errors.Is(err, os.ErrNotExist) {
		return model.AdminAccount{}, false, nil
	}
	if err != nil {
		return model.AdminAccount{}, false, fmt.Errorf("read admin account: %w", err)
	}
	account, err := model.ParseAdminAccount(data)
	if err != nil {
		return model.AdminAccount{}, false, err
	}
	return account, true, nil
}
