package model

import "testing"

func TestParseAdminAccount(t *testing.T) {
	valid := []byte(`{"username":"admin","passwordHash":"` + validTestBcryptHash + `"}`)
	account, err := ParseAdminAccount(valid)
	if err != nil {
		t.Fatal(err)
	}
	if account.Username != "admin" || account.PasswordHash != validTestBcryptHash {
		t.Fatalf("account = %+v", account)
	}

	for _, body := range []string{
		``,
		`{}`,
		`{"username":" admin","passwordHash":"` + validTestBcryptHash + `"}`,
		`{"username":"admin","passwordHash":"plaintext"}`,
	} {
		if _, err := ParseAdminAccount([]byte(body)); err == nil {
			t.Fatalf("accepted %s", body)
		}
	}
}
