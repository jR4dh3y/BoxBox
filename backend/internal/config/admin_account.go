package config

import (
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// readAdminAccount loads the account first-run setup saved. A missing file is
// not an error. A symlink, a non-regular file, or a damaged file is, so setup
// cannot start over the top of an account the server cannot trust.
func readAdminAccount(dataDir string) (model.AdminAccount, bool, error) {
	path := filepath.Join(dataDir, AdminAccountFileName)
	info, err := os.Lstat(path)
	if errors.Is(err, os.ErrNotExist) {
		return model.AdminAccount{}, false, nil
	}
	if err != nil {
		return model.AdminAccount{}, false, fmt.Errorf("inspect admin account: %w", err)
	}
	if info.Mode()&os.ModeSymlink != 0 || !info.Mode().IsRegular() {
		return model.AdminAccount{}, false, errors.New("admin account file must be a regular file")
	}
	if info.Size() == 0 || info.Size() > model.MaxAdminAccountBytes {
		return model.AdminAccount{}, false, errors.New("admin account file is empty or too large")
	}
	if err := os.Chmod(path, 0o600); err != nil {
		return model.AdminAccount{}, false, fmt.Errorf("secure admin account file: %w", err)
	}
	file, err := os.Open(path)
	if err != nil {
		return model.AdminAccount{}, false, fmt.Errorf("open admin account: %w", err)
	}
	defer file.Close()
	data, err := io.ReadAll(io.LimitReader(file, model.MaxAdminAccountBytes+1))
	if err != nil {
		return model.AdminAccount{}, false, fmt.Errorf("read admin account: %w", err)
	}
	account, err := model.ParseAdminAccount(data)
	if err != nil {
		return model.AdminAccount{}, false, err
	}
	return account, true, nil
}
