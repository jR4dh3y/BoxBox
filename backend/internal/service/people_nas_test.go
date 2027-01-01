package service

import (
	"errors"
	"reflect"
	"testing"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
)

func TestMappedIdentitiesAreNotLogins(t *testing.T) {
	s, err := NewPeopleService(filesystem.NewOsFS(), PeopleServiceConfig{
		DataDir:          t.TempDir(),
		DeclarativeUsers: map[string]string{"mira": "hash"},
		NASIdentities:    map[string]model.NASIdentity{"sam": {}, "mira": {}},
	})
	if err != nil {
		t.Fatal(err)
	}
	if got := s.OwnerMigrationStatus(); got.Ambiguous || got.VerifiedOwner != "mira" {
		t.Fatalf("migration candidates: %+v", got)
	}
	if s.AccountExists("sam") || len(s.ListShareRecipients("mira")) != 0 {
		t.Fatal("a mapping must not create an account or share recipient")
	}
	if _, err := s.ListPeople("sam"); !errors.Is(err, ErrOwnerMigrationRequired) {
		t.Fatalf("unmigrated overview: %v", err)
	}
}

func TestOwnerInvitesMappedIdentity(t *testing.T) {
	fsys, _, data, mounts, auth, _, _, _ := setupV07Fixture(t, []string{"mira"}, nil)
	cfg := PeopleServiceConfig{
		DataDir:          data,
		Mounts:           mounts,
		Auth:             auth,
		DeclarativeUsers: map[string]string{"mira": "configured"},
		SSOUsers:         []string{"jo"},
		DeclarativeOwner: []string{"mira", "zoe"},
		NASIdentities:    map[string]model.NASIdentity{"zoe": {}, "sam": {}, "mira": {}, "jo": {}},
	}
	s, err := NewPeopleService(fsys, cfg)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := s.ListPeople("jo"); !errors.Is(err, ErrOwnerRequired) {
		t.Fatalf("member overview: %v", err)
	}
	view, err := s.ListPeople("mira")
	want := []model.NASMapping{{Username: "sam", Role: model.RoleMember}, {Username: "zoe", Role: model.RoleOwner}}
	if err != nil || !reflect.DeepEqual(view.UnprovisionedNAS, want) {
		t.Fatalf("available mappings = %+v, %v", view.UnprovisionedNAS, err)
	}
	if len(view.People) != 2 || !view.People[0].SSOOnly || !view.People[0].NASMapped || !view.People[1].NASMapped {
		t.Fatalf("active accounts = %+v", view.People)
	}
	bound, err := s.CreateInvite(t.Context(), "mira", CreateInviteRequest{Username: "sam"})
	if err != nil {
		t.Fatal(err)
	}
	generic, err := s.CreateInvite(t.Context(), "mira", CreateInviteRequest{DisplayName: "Sam"})
	if err != nil {
		t.Fatal(err)
	}
	const password = "test-password"
	for _, name := range []string{"sam", "zoe"} {
		if _, _, err := s.RedeemInvite(t.Context(), generic.Token, RedeemInviteRequest{Username: name, Password: password, Confirm: password}); !errors.Is(err, ErrPersonAlreadyExists) {
			t.Fatalf("unbound invite for %s: %v", name, err)
		}
	}
	if !s.InspectInvite(generic.Token).Usable || !s.InspectInvite(bound.Token).Usable {
		t.Fatal("an unrelated invitation was consumed or replaced")
	}
	req := RedeemInviteRequest{Username: "different", Password: password, Confirm: password, DisplayName: "  Sam Liu  ", Avatar: "invalid"}
	if _, _, err := s.RedeemInvite(t.Context(), bound.Token, req); !errors.Is(err, ErrInvalidProfile) {
		t.Fatalf("invalid avatar: %v", err)
	}
	req.Avatar = "fox"
	req.DisplayName = "bad\nname"
	if _, _, err := s.RedeemInvite(t.Context(), bound.Token, req); !errors.Is(err, ErrInvalidProfile) {
		t.Fatalf("invalid name: %v", err)
	}
	req.DisplayName = "  Sam Liu  "
	_, person, err := s.RedeemInvite(t.Context(), bound.Token, req)
	if err != nil || person.Username != "sam" || !person.NASMapped || !person.HasPassword || person.DisplayName != "Sam Liu" || person.Avatar != "fox" {
		t.Fatalf("mapped redemption: %+v, %v", person, err)
	}
	reopened, err := NewPeopleService(fsys, cfg)
	if err != nil {
		t.Fatal(err)
	}
	if display, avatar := reopened.ProfileOf("sam"); display != "Sam Liu" || avatar != "fox" {
		t.Fatalf("profile: %q %q", display, avatar)
	}
	view, err = reopened.ListPeople("mira")
	if err != nil || len(view.People) != 3 || view.People[2].Username != "sam" || view.People[2].Avatar != "fox" || view.People[2].DisplayName != "Sam Liu" || !reflect.DeepEqual(view.UnprovisionedNAS, want[1:]) {
		t.Fatalf("overview after restart: %+v, %v", view, err)
	}
}
