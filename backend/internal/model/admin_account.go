package model

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
)

// AdminAccountVersion is the only admin-account.json shape this server reads.
const AdminAccountVersion = 1

// MaxAdminAccountBytes caps the saved account file. It holds one hash, not a document.
const MaxAdminAccountBytes = 4096

// AdminAccount is the password account first-run setup stores in the data directory.
type AdminAccount struct {
	Version      int    `json:"version"`
	Username     string `json:"username"`
	PasswordHash string `json:"passwordHash"`
}

// ParseAdminAccount decodes one account file. Unknown fields, trailing JSON,
// a future version, a bad name, or a hash below the configured-password floor
// are rejected so a damaged file cannot be treated as "no account yet".
func ParseAdminAccount(data []byte) (AdminAccount, error) {
	if len(data) == 0 || len(data) > MaxAdminAccountBytes {
		return AdminAccount{}, errors.New("admin account file is empty or too large")
	}
	decoder := json.NewDecoder(bytes.NewReader(data))
	decoder.DisallowUnknownFields()
	var account AdminAccount
	if err := decoder.Decode(&account); err != nil {
		return AdminAccount{}, fmt.Errorf("decode admin account: %w", err)
	}
	var trailing json.RawMessage
	if err := decoder.Decode(&trailing); !errors.Is(err, io.EOF) {
		if err == nil {
			return AdminAccount{}, errors.New("admin account file has trailing data")
		}
		return AdminAccount{}, fmt.Errorf("decode admin account: %w", err)
	}
	if account.Version != AdminAccountVersion {
		return AdminAccount{}, fmt.Errorf("unsupported admin account version %d", account.Version)
	}
	if !ValidUsername(account.Username) {
		return AdminAccount{}, fmt.Errorf("admin account username is invalid")
	}
	if !isBcryptHash(account.PasswordHash) {
		return AdminAccount{}, errors.New("admin account password must be a bcrypt hash with cost at least 10")
	}
	return account, nil
}
