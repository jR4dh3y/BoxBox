package config

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// readAdminAccount loads the account first-run setup saved. A missing file is
// not an error. Any other entry, such as a symlink, is: setup would refuse to
// replace it, so the server would have neither setup nor an account.
func readAdminAccount(dataDir string) (model.AdminAccount, bool, error) {
	path := filepath.Join(dataDir, AdminAccountFileName)
	info, err := os.Lstat(path)
	if errors.Is(err, os.ErrNotExist) {
		return model.AdminAccount{}, false, nil
	}
	if err == nil && !info.Mode().IsRegular() {
		return model.AdminAccount{}, false, errors.New("admin account file must be a regular file")
	}
	data, err := os.ReadFile(path)
	if err != nil {
		return model.AdminAccount{}, false, fmt.Errorf("read admin account: %w", err)
	}
	account, err := model.ParseAdminAccount(data)
	if err != nil {
		return model.AdminAccount{}, false, err
	}
	return account, true, nil
}
