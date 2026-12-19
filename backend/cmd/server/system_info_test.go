package main

import (
	"encoding/json"
	"net/http"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/buildinfo"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

func TestSystemInfoReportsBuildVersionToSignedInClients(t *testing.T) {
	previous := buildinfo.Version
	buildinfo.Version = "v0.4.2-5-g7d06b2df"
	t.Cleanup(func() { buildinfo.Version = previous })
	router := connectRouterFixture(t, false)

	connectRequest(t, router, "GET", "/system/info", "", "", http.StatusUnauthorized)

	account := connectLogin(t, router, "alice")
	redeemed := connectRedeem(t, router, connectEnable(t, router, account), "Desktop", http.StatusOK)
	var client service.ConnectRedemption
	if err := json.Unmarshal(redeemed.Body.Bytes(), &client); err != nil || client.Credential == "" {
		t.Fatal("missing paired credential")
	}
	for name, token := range map[string]string{"account": account, "paired client": client.Credential} {
		rec := connectRequest(t, router, "GET", "/system/info", token, "", http.StatusOK)
		var info struct {
			Version string `json:"version"`
		}
		if err := json.Unmarshal(rec.Body.Bytes(), &info); err != nil || info.Version != "v0.4.2-5-g7d06b2df" {
			t.Fatalf("%s got %q, want the stamped build version", name, rec.Body.String())
		}
	}
}
