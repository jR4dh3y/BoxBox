package model

import (
	"encoding/json"
	"errors"
	"fmt"
)

// AdminAccount is the password account first-run setup stores in the data directory.
type AdminAccount struct {
	Username     string `json:"username"`
	PasswordHash string `json:"passwordHash"`
}

// ParseAdminAccount decodes the account file. A damaged file is an error, so
// setup cannot start over the top of an account the server cannot read.
func ParseAdminAccount(data []byte) (AdminAccount, error) {
	var account AdminAccount
	if err := json.Unmarshal(data, &account); err != nil {
		return AdminAccount{}, fmt.Errorf("decode admin account: %w", err)
	}
	if !ValidUsername(account.Username) {
		return AdminAccount{}, errors.New("admin account username is invalid")
	}
	if !isBcryptHash(account.PasswordHash) {
		return AdminAccount{}, errors.New("admin account password must be a bcrypt hash with cost at least 10")
	}
	return account, nil
}
