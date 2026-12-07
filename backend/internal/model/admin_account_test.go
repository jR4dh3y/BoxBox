package model

import "testing"

func TestParseAdminAccount(t *testing.T) {
	valid := []byte(`{"version":1,"username":"admin","passwordHash":"` + validTestBcryptHash + `"}`)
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
		`{"version":2,"username":"admin","passwordHash":"` + validTestBcryptHash + `"}`,
		`{"version":1,"username":" admin","passwordHash":"` + validTestBcryptHash + `"}`,
		`{"version":1,"username":"admin","passwordHash":"plaintext"}`,
		`{"version":1,"username":"admin","passwordHash":"` + validTestBcryptHash + `","extra":true}`,
		`{"version":1,"username":"admin","passwordHash":"` + validTestBcryptHash + `"}{"version":1}`,
	} {
		if _, err := ParseAdminAccount([]byte(body)); err == nil {
			t.Fatalf("accepted %s", body)
		}
	}
}
