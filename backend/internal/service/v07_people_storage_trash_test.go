package service

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/authcontext"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/websocket"
	"golang.org/x/crypto/bcrypt"
)

func setupV07Fixture(t *testing.T, owners []string, extraUsers map[string]string) (
	fsys filesystem.FS,
	rootDir string,
	dataDir string,
	reg *MountRegistry,
	authSvc AuthService,
	connectSvc *ConnectService,
	peopleSvc *PeopleService,
	trashSvc *TrashService,
) {
	t.Helper()
	rootDir = t.TempDir()
	dataDir = filepath.Join(rootDir, "data")
	mediaDir := filepath.Join(rootDir, "Media")
	photosDir := filepath.Join(mediaDir, "Photos")
	moviesDir := filepath.Join(mediaDir, "Movies")
	archiveDir := filepath.Join(rootDir, "Archive")

	for _, d := range []string{dataDir, photosDir, moviesDir, archiveDir} {
		if err := os.MkdirAll(d, 0o755); err != nil {
			t.Fatalf("mkdir %s: %v", d, err)
		}
	}
	if err := os.WriteFile(filepath.Join(photosDir, "beach.jpg"), []byte("beach-photo-bytes"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(moviesDir, "secret.mkv"), []byte("secret-movie-bytes"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(archiveDir, "old.txt"), []byte("archived"), 0o644); err != nil {
		t.Fatal(err)
	}

	fsys = filesystem.NewOsFS()
	hash, err := bcrypt.GenerateFromPassword([]byte("owner-password-123"), bcrypt.MinCost)
	if err != nil {
		t.Fatal(err)
	}
	users := map[string]string{"mira": string(hash)}
	userSources := map[string]model.ConfigSource{"mira": model.ConfigSourceYAML}
	for u, h := range extraUsers {
		users[u] = h
		userSources[u] = model.ConfigSourceYAML
	}

	declMounts := []model.MountPoint{
		{Name: "Media", Path: mediaDir, Kind: model.MountKindDrive},
		{Name: "Archive", Path: archiveDir, ReadOnly: true, Kind: model.MountKindDrive},
	}
	mountSrc := map[string]model.ConfigSource{
		"Media":   model.ConfigSourceYAML,
		"Archive": model.ConfigSourceYAML,
	}

	hub := websocket.NewHub()
	reg, err = NewMountRegistry(fsys, MountRegistryConfig{
		DataDir:           dataDir,
		ConfigFile:        "/etc/boxbox/config.yaml",
		DeclarativeMounts: declMounts,
		MountSources:      mountSrc,
		Hub:               hub,
	})
	if err != nil {
		t.Fatalf("NewMountRegistry: %v", err)
	}

	authSvc, err = NewAuthService(fsys, AuthServiceConfig{
		DataDir:   dataDir,
		JWTSecret: "0123456789abcdef0123456789abcdef",
		Users:     users,
	})
	if err != nil {
		t.Fatalf("NewAuthService: %v", err)
	}
	connectSvc, err = NewConnectService(fsys, authSvc, ConnectServiceConfig{
		DataDir: dataDir,
		Users:   users,
	})
	if err != nil {
		t.Fatalf("NewConnectService: %v", err)
	}
	recent := NewRecentStore(fsys, dataDir)
	peopleSvc, err = NewPeopleService(fsys, PeopleServiceConfig{
		DataDir:          dataDir,
		ServerName:       "Home Lab",
		ConfigFile:       "/etc/boxbox/config.yaml",
		DeclarativeUsers: users,
		DeclarativeSrc:   userSources,
		DeclarativeOwner: owners,
		OwnerSource:      model.ConfigSourceYAML,
		Auth:             authSvc,
		Connect:          connectSvc,
		Mounts:           reg,
		Recent:           recent,
		Hub:              hub,
	})
	if err != nil {
		t.Fatalf("NewPeopleService: %v", err)
	}
	trashSvc, err = NewTrashService(fsys, dataDir, reg, peopleSvc)
	if err != nil {
		t.Fatalf("NewTrashService: %v", err)
	}
	return fsys, rootDir, dataDir, reg, authSvc, connectSvc, peopleSvc, trashSvc
}

func TestMyAccessFollowsFileAccessBeforeAndAfterOwnerSetup(t *testing.T) {
	_, _, _, mounts, _, _, people, _ := setupV07Fixture(t, nil, map[string]string{"alex": "configured"})
	for _, user := range []string{"alex", "mira", "unknown", ""} {
		entries := people.MyAccess(t.Context(), user)
		visible := people.FilterMounts(user, mounts.EffectiveMounts())
		if len(entries) != len(visible) {
			t.Fatalf("%q sees %d drives but My access reports %d", user, len(visible), len(entries))
		}
		for i, entry := range entries {
			if entry.Path != visible[i].Name || !entry.Capabilities.View || entry.Capabilities.CanWrite() == visible[i].ReadOnly || entry.Source != "Legacy account" {
				t.Fatalf("unexpected access for %q on %s: %+v", user, visible[i].Name, entry)
			}
		}
	}
	_, _, _, _, _, _, configured, _ := setupV07Fixture(t, []string{"mira"}, map[string]string{"alex": "configured"})
	if entries := configured.MyAccess(t.Context(), "alex"); len(entries) != 0 {
		t.Fatalf("a member without grants saw %+v", entries)
	}
}

func TestV07OwnerMigrationSingleAndAmbiguous(t *testing.T) {
	// Single legacy owner: migration required, not ambiguous, verified owner can migrate explicitly.
	_, _, _, _, _, _, peopleSingle, _ := setupV07Fixture(t, nil, nil)
	st := peopleSingle.OwnerMigrationStatus()
	if !st.Required || st.Ambiguous || st.VerifiedOwner != "mira" {
		t.Fatalf("expected single verified legacy owner mira, got %+v", st)
	}
	if err := peopleSingle.RequireOwner("mira"); !errors.Is(err, ErrOwnerMigrationRequired) {
		t.Fatalf("expected ErrOwnerMigrationRequired before migration, got %v", err)
	}
	after, err := peopleSingle.MigrateLegacyOwner("mira", "mira")
	if err != nil || after.Required {
		t.Fatalf("expected migration success, got %+v err=%v", after, err)
	}
	if !peopleSingle.IsOwner("mira") {
		t.Fatal("mira should be owner after explicit migration")
	}

	// Ambiguous multi-user legacy setup: must require operator config/env selection.
	h2, _ := bcrypt.GenerateFromPassword([]byte("second-password-123"), bcrypt.MinCost)
	_, _, _, _, _, _, peopleAmbig, _ := setupV07Fixture(t, nil, map[string]string{"alex": string(h2)})
	stAmbig := peopleAmbig.OwnerMigrationStatus()
	if !stAmbig.Required || !stAmbig.Ambiguous {
		t.Fatalf("expected ambiguous legacy migration, got %+v", stAmbig)
	}
	if _, err := peopleAmbig.MigrateLegacyOwner("mira", "mira"); !errors.Is(err, ErrOwnerMigrationRequired) {
		t.Fatalf("expected ErrOwnerMigrationRequired on ambiguous migration, got %v", err)
	}
}

func TestV07GrantsSiblingIsolationRestartAndLastOwner(t *testing.T) {
	fsys, rootDir, dataDir, reg, authSvc, connectSvc, peopleSvc, _ := setupV07Fixture(t, []string{"mira"}, nil)
	ctx := context.Background()

	// Last owner cannot be demoted (and YAML owner is config-locked).
	if _, err := peopleSvc.UpdatePerson(ctx, "mira", "mira", UpdatePersonRequest{Role: model.RoleMember}); !errors.Is(err, ErrConfigLocked) {
		t.Fatalf("expected ErrConfigLocked for YAML owner demotion, got %v", err)
	}

	// Create GUI member sam with view-only grant on Media/Photos.
	// Attempting edit on read-only Archive must return GrantValidationError.
	_, err := peopleSvc.CreatePerson(ctx, "mira", CreatePersonRequest{
		Username:    "sam",
		DisplayName: "Sam Patel",
		Password:    "sam-password-123",
		Confirm:     "sam-password-123",
		Role:        model.RoleMember,
		Grants:      []model.GrantInput{{Path: "Archive", Level: model.GrantLevelEdit}},
	})
	var gve *GrantValidationError
	if !errors.As(err, &gve) || len(gve.Issues) != 1 || gve.Issues[0].Code != "READ_ONLY" {
		t.Fatalf("expected READ_ONLY GrantValidationError on Archive edit, got %v", err)
	}

	sam, err := peopleSvc.CreatePerson(ctx, "mira", CreatePersonRequest{
		Username:    "sam",
		DisplayName: "Sam Patel",
		Password:    "sam-password-123",
		Confirm:     "sam-password-123",
		Role:        model.RoleMember,
		Grants:      []model.GrantInput{{Path: "Media/Photos", Level: model.GrantLevelView}},
	})
	if err != nil || sam.Username != "sam" || len(sam.Grants) != 1 {
		t.Fatalf("CreatePerson failed: %+v err=%v", sam, err)
	}

	// Sam can log in immediately without restart.
	if _, err := authSvc.Login(ctx, "sam", "sam-password-123"); err != nil {
		t.Fatalf("sam login failed: %v", err)
	}

	// Enforce grants across FileService and SearchService: Photos allowed, sibling Movies denied, write denied.
	fileSvc := NewFileService(fsys, FileServiceConfig{Mounts: reg.EffectiveMounts, Authorizer: peopleSvc})
	searchSvc := NewSearchService(fsys, SearchServiceConfig{Mounts: reg.EffectiveMounts, Authorizer: peopleSvc})
	samCtx := authcontext.WithUsername(ctx, "sam")

	roots := fileSvc.ListMountPointsForUser(samCtx)
	if len(roots) != 1 || roots[0].Name != "Media/Photos" || !roots[0].ReadOnly {
		t.Fatalf("expected sam roots=[Media/Photos (ro)], got %+v", roots)
	}
	if _, err := fileSvc.List(samCtx, "Media/Photos"); err != nil {
		t.Fatalf("sam should list Media/Photos: %v", err)
	}
	if _, err := fileSvc.List(samCtx, "Media/Movies"); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("sam must be denied sibling Media/Movies, got %v", err)
	}
	if _, err := fileSvc.List(samCtx, "Media"); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("sam must be denied parent Media, got %v", err)
	}
	if err := fileSvc.CreateDir(samCtx, "Media/Photos/newdir"); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("view-only sam must be denied write, got %v", err)
	}
	if _, err := searchSvc.Search(samCtx, "Media", "secret"); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("sam search outside granted folder must be denied, got %v", err)
	}
	results, err := searchSvc.Search(samCtx, "Media/Photos", "beach")
	if err != nil || len(results) != 1 {
		t.Fatalf("sam search inside Media/Photos should find beach.jpg, got %+v err=%v", results, err)
	}

	// Simulate server restart: reload AuthService + PeopleService from dataDir and verify GUI user & grants persist!
	auth2, err := NewAuthService(fsys, AuthServiceConfig{
		DataDir:   dataDir,
		JWTSecret: "0123456789abcdef0123456789abcdef",
		Users:     map[string]string{},
	})
	if err != nil {
		t.Fatal(err)
	}
	people2, err := NewPeopleService(fsys, PeopleServiceConfig{
		DataDir:          dataDir,
		DeclarativeOwner: []string{"mira"},
		Auth:             auth2,
		Connect:          connectSvc,
		Mounts:           reg,
	})
	if err != nil {
		t.Fatal(err)
	}
	if _, err := auth2.Login(ctx, "sam", "sam-password-123"); err != nil {
		t.Fatalf("GUI user sam should still log in after restart: %v", err)
	}
	if !people2.CanSeePath("sam", "Media/Photos/beach.jpg") || people2.CanSeePath("sam", "Media/Movies/secret.mkv") {
		t.Fatalf("sam grants did not persist cleanly across restart")
	}

	// Verify last GUI owner protection when only GUI owners exist.
	_ = rootDir
	peopleGUIOnly, err := NewPeopleService(fsys, PeopleServiceConfig{
		DataDir: filepath.Join(t.TempDir(), "data"),
		Auth:    auth2,
		Mounts:  reg,
	})
	if err != nil {
		t.Fatal(err)
	}
	peopleGUIOnly.NoteSetupOwner("solo", "otter")
	if _, avatar := peopleGUIOnly.ProfileOf("solo"); avatar != "otter" {
		t.Fatalf("expected setup owner avatar otter, got %q", avatar)
	}
	if err := peopleGUIOnly.DeletePerson(ctx, "solo", "solo"); !errors.Is(err, ErrLastOwner) {
		t.Fatalf("expected ErrLastOwner deleting last GUI owner, got %v", err)
	}
}

func TestV07ConcurrentInviteRedemptionAndReplacement(t *testing.T) {
	_, _, _, _, _, _, peopleSvc, _ := setupV07Fixture(t, []string{"mira"}, nil)
	ctx := context.Background()

	inv1, err := peopleSvc.CreateInvite(ctx, "mira", CreateInviteRequest{
		Username:       "joli",
		DisplayName:    "Jo Li",
		Role:           model.RoleMember,
		Grants:         []model.GrantInput{{Path: "Media/Photos", Level: model.GrantLevelView}},
		ExpiresInHours: 24,
	})
	if err != nil {
		t.Fatalf("CreateInvite 1: %v", err)
	}

	// Replacing pending invite invalidates inv1 immediately.
	inv2, err := peopleSvc.CreateInvite(ctx, "mira", CreateInviteRequest{
		Username:       "joli",
		DisplayName:    "Jo Li",
		Role:           model.RoleMember,
		Grants:         []model.GrantInput{{Path: "Media/Photos", Level: model.GrantLevelEdit}},
		ExpiresInHours: 24,
		ReplaceID:      inv1.Invite.ID,
	})
	if err != nil {
		t.Fatalf("CreateInvite 2: %v", err)
	}
	if prev := peopleSvc.InspectInvite(inv1.Token); prev.Usable || prev.Status != model.InviteStatusReplaced {
		t.Fatalf("expected replaced invite to be unusable, got %+v", prev)
	}

	// 8 concurrent redemptions on inv2 -> exactly 1 succeeds!
	var successes atomic.Int32
	var usedErrs atomic.Int32
	var wg sync.WaitGroup
	for i := 0; i < 8; i++ {
		wg.Add(1)
		go func() {
			defer wg.Done()
			_, _, rerr := peopleSvc.RedeemInvite(ctx, inv2.Token, RedeemInviteRequest{Username: "joli", Password: "joli-password-123", Confirm: "joli-password-123"})
			if rerr == nil {
				successes.Add(1)
			} else if errors.Is(rerr, ErrInviteUsed) || errors.Is(rerr, ErrPersonAlreadyExists) {
				usedErrs.Add(1)
			}
		}()
	}
	wg.Wait()
	if successes.Load() != 1 || usedErrs.Load() != 7 {
		t.Fatalf("concurrent invite redemption must allow exactly 1 winner: successes=%d used=%d", successes.Load(), usedErrs.Load())
	}
}

func TestV07RevocationDuringQueuedJob(t *testing.T) {
	fsys, _, _, reg, _, _, peopleSvc, _ := setupV07Fixture(t, []string{"mira"}, nil)
	ctx := context.Background()

	_, err := peopleSvc.CreatePerson(ctx, "mira", CreatePersonRequest{
		Username: "sam",
		Password: "sam-password-123",
		Confirm:  "sam-password-123",
		Role:     model.RoleMember,
		Grants:   []model.GrantInput{{Path: "Media/Photos", Level: model.GrantLevelEdit}},
	})
	if err != nil {
		t.Fatal(err)
	}

	hub := websocket.NewHub()
	jobSvc := NewJobService(fsys, hub, JobServiceConfig{
		Workers:    1,
		Mounts:     reg.EffectiveMounts,
		Authorizer: peopleSvc,
	})
	samCtx := authcontext.WithUsername(ctx, "sam")

	// Queue a copy job BEFORE starting workers so it stays queued.
	job, err := jobSvc.Create(samCtx, model.JobParams{
		Type:       model.JobTypeCopy,
		SourcePath: "Media/Photos/beach.jpg",
		DestPath:   "Media/Photos/beach-copy.jpg",
	})
	if err != nil {
		t.Fatalf("Create job: %v", err)
	}

	// Revoke sam's grant while job is still queued!
	if _, err := peopleSvc.UpdatePerson(ctx, "mira", "sam", UpdatePersonRequest{
		Role:   model.RoleMember,
		Grants: []model.GrantInput{},
	}); err != nil {
		t.Fatal(err)
	}

	// Start workers; job MUST fail with permission error and NOT copy the file.
	runCtx, cancel := context.WithCancel(ctx)
	defer cancel()
	jobSvc.Start(runCtx)
	defer jobSvc.Stop()

	deadline := time.Now().Add(3 * time.Second)
	for time.Now().Before(deadline) {
		cur, err := jobSvc.Get(samCtx, job.ID)
		if err == nil && cur.State.IsTerminal() {
			if cur.State != model.JobStateFailed {
				t.Fatalf("expected queued job to fail after revocation, got state=%s", cur.State)
			}
			return
		}
		time.Sleep(25 * time.Millisecond)
	}
	t.Fatal("timed out waiting for revoked queued job to fail")
}

func TestV07BoundedTrashIsolationAndRestoreConflicts(t *testing.T) {
	fsys, _, _, reg, _, _, peopleSvc, trashSvc := setupV07Fixture(t, []string{"mira"}, nil)
	ctx := context.Background()
	miraCtx := authcontext.WithUsername(ctx, "mira")

	// Set a small Trash budget of 40 bytes on Media to test budget enforcement & eviction.
	if _, err := reg.UpdateTrashPolicy("Media", model.TrashPolicy{
		Enabled:       true,
		MaxBytes:      40,
		RetentionDays: 30,
	}); err != nil {
		t.Fatal(err)
	}

	// Move Media/Photos/beach.jpg (17 bytes) to Trash.
	res, err := trashSvc.MoveToTrash(miraCtx, "mira", []string{"Media/Photos/beach.jpg"})
	if err != nil || len(res.Items) != 1 || len(res.RecoveryUnavailable) != 0 {
		t.Fatalf("MoveToTrash failed: %+v err=%v", res, err)
	}
	trashedID := res.Items[0].ID

	// Retained content MUST be hidden from List, GetInfo, Search, and Share links!
	fileSvc := NewFileService(fsys, FileServiceConfig{Mounts: reg.EffectiveMounts, Authorizer: peopleSvc})
	searchSvc := NewSearchService(fsys, SearchServiceConfig{Mounts: reg.EffectiveMounts, Authorizer: peopleSvc})

	listing, err := fileSvc.List(miraCtx, "Media")
	if err != nil {
		t.Fatal(err)
	}
	for _, it := range listing.Items {
		if it.Name == model.TrashStorageDirName {
			t.Fatal(".boxbox-trash must never appear in directory listings")
		}
	}
	if _, err := fileSvc.GetInfo(miraCtx, "Media/.boxbox-trash/"+trashedID); !errors.Is(err, ErrPathNotFound) {
		t.Fatalf("direct read of .boxbox-trash must return ErrPathNotFound, got %v", err)
	}
	sr, err := searchSvc.Search(miraCtx, "Media", trashedID)
	if err != nil || len(sr) != 0 {
		t.Fatalf("search must never return retained trash content, got %+v err=%v", sr, err)
	}

	// Create a conflicting file at the original path, then restore:
	// 1. Default conflict=fail MUST NOT overwrite.
	if err := fileSvc.WriteFile(miraCtx, "Media/Photos/beach.jpg", []byte("new-version")); err != nil {
		// File doesn't exist yet -> use CreateFile.
		f, cerr := fileSvc.CreateFile(miraCtx, "Media/Photos/beach.jpg")
		if cerr != nil {
			t.Fatal(cerr)
		}
		_, _ = f.Write([]byte("new-version"))
		_ = f.Close()
	}
	if _, err := trashSvc.Restore(miraCtx, "mira", trashedID, model.TrashConflictFail); !errors.Is(err, ErrTrashConflict) {
		t.Fatalf("expected ErrTrashConflict when restoring over existing file, got %v", err)
	}
	// 2. Restore with keep_both creates a restored sibling and preserves existing file.
	restored, err := trashSvc.Restore(miraCtx, "mira", trashedID, model.TrashConflictKeepBoth)
	if err != nil || !restored.Renamed || !strings.Contains(restored.RestoredPath, "restored") {
		t.Fatalf("expected keep_both renamed restore, got %+v err=%v", restored, err)
	}

	// 3. Item larger than budget (40 bytes) returns RecoveryUnavailable with reason instead of silent permanent delete.
	bigF, err := fileSvc.CreateFile(miraCtx, "Media/Photos/huge.bin")
	if err != nil {
		t.Fatal(err)
	}
	_, _ = bigF.Write([]byte(strings.Repeat("x", 100)))
	_ = bigF.Close()
	bigRes, err := trashSvc.MoveToTrash(miraCtx, "mira", []string{"Media/Photos/huge.bin"})
	if err != nil || len(bigRes.Items) != 0 || len(bigRes.RecoveryUnavailable) != 1 {
		t.Fatalf("expected RecoveryUnavailable for over-budget item, got %+v err=%v", bigRes, err)
	}

	// 4. Policy preview accurately counts items that would be evicted when shrinking retention/budget.
	_, err = trashSvc.MoveToTrash(miraCtx, "mira", []string{"Media/Photos/beach.jpg"})
	if err != nil {
		t.Fatal(err)
	}
	preview := trashSvc.PreviewPolicy("Media", model.TrashPolicy{Enabled: false, MaxBytes: 0, RetentionDays: 0})
	if preview.CurrentItems != 1 || preview.EvictedItems != 1 || preview.RemainingItems != 0 {
		t.Fatalf("unexpected trash policy preview: %+v", preview)
	}
}

func TestMissingDrivePreviewsKeepNASAccessSeparateFromMountPolicy(t *testing.T) {
	_, _, _, reg, _, _, _, _ := setupV07Fixture(t, []string{"mira"}, nil)
	reg.nasEnabled = true
	path := t.TempDir()
	check := func(want model.MountStatus) {
		t.Helper()
		for _, readOnly := range []bool{false, true} {
			diag := reg.DiagnoseMissingDrive(model.MissingDriveRequest{ExpectedPath: path, ReadOnly: readOnly}, nil)
			if diag.PathStatus != want || strings.Contains(diag.ComposePreview, ":ro,rslave") != readOnly ||
				!strings.Contains(diag.ConfigPreview, fmt.Sprintf("read_only: %t", readOnly)) {
				t.Fatalf("expected status %s and read_only %t in both previews: %+v", want, readOnly, diag)
			}
		}
	}
	check(model.MountStatusAvailable)
	if err := os.Chmod(path, 0o555); err != nil {
		t.Fatal(err)
	}
	if isDirectoryWritable(path) {
		t.Skip("test process can bypass directory permissions")
	}
	check(model.MountStatusReadOnly)
}

func TestV07MissingDriveDiagnosticsAndDirectSharing(t *testing.T) {
	_, _, _, reg, _, _, peopleSvc, _ := setupV07Fixture(t, []string{"mira"}, nil)
	ctx := context.Background()

	// Missing drive diagnostic returns YAML-escaped Compose & config previews without exposing secrets.
	diag := reg.DiagnoseMissingDrive(model.MissingDriveRequest{
		ExpectedPath: "/media/my drive: 2026",
		MountName:    "USB Drive",
		ReadOnly:     true,
	}, nil)
	if diag.PathStatus != model.MountStatusUnavailable {
		t.Fatalf("expected unavailable status, got %s", diag.PathStatus)
	}
	if !strings.Contains(diag.ComposePreview, "USB") && !strings.Contains(diag.ComposePreview, "/media/my drive: 2026") {
		t.Fatalf("expected escaped path in ComposePreview, got:\n%s", diag.ComposePreview)
	}
	if !strings.Contains(diag.ConfigPreview, "USB Drive") {
		t.Fatalf("expected mount name in ConfigPreview, got:\n%s", diag.ConfigPreview)
	}
	if len(diag.Findings) < 3 {
		t.Fatalf("expected separated permissions, bind, and nested mount findings, got %+v", diag.Findings)
	}

	// Direct sharing ("Shared with me") + revocation.
	_, err := peopleSvc.CreatePerson(ctx, "mira", CreatePersonRequest{
		Username: "sam",
		Password: "sam-password-123",
		Confirm:  "sam-password-123",
		Role:     model.RoleMember,
	})
	if err != nil {
		t.Fatal(err)
	}
	ds, err := peopleSvc.ShareWithPerson(ctx, "mira", "Media/Photos", "sam", model.GrantLevelView, nil)
	if err != nil {
		t.Fatalf("ShareWithPerson: %v", err)
	}
	shared := peopleSvc.ListSharedWithMe(ctx, "sam")
	if len(shared) != 1 || shared[0].Path != "Media/Photos" || shared[0].GrantedBy != "mira" {
		t.Fatalf("unexpected Shared with me list: %+v", shared)
	}
	if !peopleSvc.CanSeePath("sam", "Media/Photos/beach.jpg") {
		t.Fatal("sam should see directly shared folder contents")
	}
	if err := peopleSvc.RevokeDirectShare(ctx, "mira", ds.ID); err != nil {
		t.Fatalf("RevokeDirectShare: %v", err)
	}
	if peopleSvc.CanSeePath("sam", "Media/Photos/beach.jpg") {
		t.Fatal("sam should lose access immediately after direct share revocation")
	}
}

func TestV07OverlappingMountsConfigConflictsAndRescan(t *testing.T) {
	t.Parallel()
	tmp := t.TempDir()
	dataDir := filepath.Join(tmp, "data")
	parentRoot := filepath.Join(tmp, "storage")
	mediaDir := filepath.Join(parentRoot, "Media")
	if err := os.MkdirAll(filepath.Join(mediaDir, "Photos"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Join(mediaDir, "Movies"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(mediaDir, "Photos", "ok.txt"), []byte("ok"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(mediaDir, "Movies", "secret.txt"), []byte("nope"), 0o644); err != nil {
		t.Fatal(err)
	}
	guiExtra := filepath.Join(tmp, "Extra")
	if err := os.MkdirAll(guiExtra, 0o755); err != nil {
		t.Fatal(err)
	}

	fsys := filesystem.NewOsFS()
	hash, err := bcrypt.GenerateFromPassword([]byte("mira-pass-123"), bcrypt.MinCost)
	if err != nil {
		t.Fatal(err)
	}
	users := map[string]string{"mira": string(hash)}
	conflicts := []model.ConfigConflict{{
		Kind:    "mount",
		Key:     "Media",
		Sources: []string{"yaml", "env"},
		Winner:  "env",
		Message: "Mount Media is defined in both YAML and environment; environment takes precedence.",
	}}
	hub := websocket.NewHub()
	reg, err := NewMountRegistry(fsys, MountRegistryConfig{
		DataDir: dataDir,
		DeclarativeMounts: []model.MountPoint{
			{Name: "AllStorage", Path: parentRoot, Kind: model.MountKindDrive},
			{Name: "Media", Path: mediaDir, Kind: model.MountKindDrive},
		},
		MountSources: map[string]model.ConfigSource{
			"AllStorage": model.ConfigSourceYAML,
			"Media":      model.ConfigSourceEnv,
		},
		BaseConflicts: conflicts,
		Hub:           hub,
	})
	if err != nil {
		t.Fatalf("NewMountRegistry: %v", err)
	}
	authSvc, err := NewAuthService(fsys, AuthServiceConfig{
		Users:     users,
		JWTSecret: "0123456789abcdef0123456789abcdef",
		DataDir:   dataDir,
	})
	if err != nil {
		t.Fatalf("NewAuthService: %v", err)
	}
	connectSvc, err := NewConnectService(fsys, authSvc, ConnectServiceConfig{
		DataDir: dataDir,
		Users:   users,
	})
	if err != nil {
		t.Fatalf("NewConnectService: %v", err)
	}
	peopleSvc, err := NewPeopleService(fsys, PeopleServiceConfig{
		DataDir:          dataDir,
		ServerName:       "Overlap Test",
		DeclarativeUsers: users,
		DeclarativeSrc:   map[string]model.ConfigSource{"mira": model.ConfigSourceYAML},
		DeclarativeOwner: []string{"mira"},
		OwnerSource:      model.ConfigSourceYAML,
		BaseConflicts:    conflicts,
		Auth:             authSvc,
		Connect:          connectSvc,
		Mounts:           reg,
		Hub:              hub,
	})
	if err != nil {
		t.Fatalf("NewPeopleService: %v", err)
	}
	fileSvc := NewFileService(fsys, FileServiceConfig{
		Mounts:     reg.EffectiveMounts,
		Authorizer: peopleSvc,
	})
	ctx := context.Background()

	// Locked YAML/env mount cannot be deleted or modified via GUI.
	if err := reg.RemoveGUIMount(ctx, "Media"); !errors.Is(err, ErrConfigLocked) {
		t.Fatalf("expected ErrConfigLocked removing env mount, got %v", err)
	}
	// Overview reports conflicts without exposing secrets.
	ov := reg.Overview(ctx, nil)
	if len(ov.Conflicts) != 1 || ov.Conflicts[0].Winner != "env" {
		t.Fatalf("expected config conflict in overview, got %+v", ov.Conflicts)
	}
	// Adding a GUI mount + Rescan atomically updates EffectiveMounts and increments RescanVersion.
	beforeVer := ov.RescanVersion
	if _, err := reg.AddGUIMount(ctx, model.MountPoint{Name: "Extra", Path: guiExtra}); err != nil {
		t.Fatalf("AddGUIMount: %v", err)
	}
	rescan := reg.Rescan(ctx)
	if rescan.Overview.RescanVersion <= beforeVer {
		t.Fatalf("expected RescanVersion > %d, got %d", beforeVer, rescan.Overview.RescanVersion)
	}

	// Overlapping parent mount: grant sam only Media/Photos.
	if _, err := peopleSvc.CreatePerson(ctx, "mira", CreatePersonRequest{
		Username: "sam",
		Password: "sam-password-123",
		Confirm:  "sam-password-123",
		Role:     model.RoleMember,
		Grants:   []model.GrantInput{{Path: "Media/Photos", Level: model.GrantLevelView}},
	}); err != nil {
		t.Fatal(err)
	}
	samCtx := authcontext.WithUsername(ctx, "sam")
	if _, err := fileSvc.List(samCtx, "Media/Photos"); err != nil {
		t.Fatalf("sam should list Media/Photos: %v", err)
	}
	// Accessing sibling via overlapping parent mount AllStorage MUST be refused.
	if _, err := fileSvc.List(samCtx, "AllStorage/Media/Movies"); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("sam must be denied overlapping parent mount sibling, got %v", err)
	}
	if _, err := fileSvc.List(samCtx, "AllStorage"); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("sam must be denied ungranted parent mount AllStorage, got %v", err)
	}
}

func TestV07ReviewSecurityFixes(t *testing.T) {
	ctx := context.Background()
	tmp := t.TempDir()
	dataDir := filepath.Join(tmp, "data")
	mediaDir := filepath.Join(tmp, "media")
	publicDir := filepath.Join(mediaDir, "Public")
	privateDir := filepath.Join(mediaDir, "Private")
	teamDir := filepath.Join(mediaDir, "Team")
	for _, d := range []string{dataDir, publicDir, privateDir, teamDir} {
		if err := os.MkdirAll(d, 0o755); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.WriteFile(filepath.Join(privateDir, "secret.txt"), []byte("secret"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(teamDir, "doc.txt"), []byte("team"), 0o644); err != nil {
		t.Fatal(err)
	}
	// Symlink inside editable Public pointing into view-only Private.
	if err := os.Symlink(filepath.Join(privateDir, "secret.txt"), filepath.Join(publicDir, "jump.txt")); err != nil {
		t.Fatal(err)
	}
	// Symlink pointing to filesystem root.
	rootLink := filepath.Join(tmp, "root-link")
	if err := os.Symlink(string(filepath.Separator), rootLink); err != nil {
		t.Fatal(err)
	}

	fsys := filesystem.NewOsFS()
	hash, err := bcrypt.GenerateFromPassword([]byte("owner-pass-123"), bcrypt.MinCost)
	if err != nil {
		t.Fatal(err)
	}
	users := map[string]string{"owner": string(hash)}
	hub := websocket.NewHub()
	reg, err := NewMountRegistry(fsys, MountRegistryConfig{
		DataDir:        dataDir,
		AllowRootMount: false,
		DeclarativeMounts: []model.MountPoint{
			{Name: "Media", Path: mediaDir, Kind: model.MountKindDrive},
		},
		MountSources: map[string]model.ConfigSource{"Media": model.ConfigSourceYAML},
		Hub:          hub,
	})
	if err != nil {
		t.Fatal(err)
	}
	// 1. GUI mount via symlink resolving to "/" must be rejected.
	if _, err := reg.AddGUIMount(ctx, model.MountPoint{Name: "RootEscape", Path: rootLink}); !errors.Is(err, ErrInvalidMountInput) {
		t.Fatalf("expected ErrInvalidMountInput for symlink to /, got %v", err)
	}

	authSvc, err := NewAuthService(fsys, AuthServiceConfig{
		Users:     users,
		JWTSecret: "0123456789abcdef0123456789abcdef",
		DataDir:   dataDir,
	})
	if err != nil {
		t.Fatal(err)
	}
	peopleSvc, err := NewPeopleService(fsys, PeopleServiceConfig{
		DataDir:          dataDir,
		ServerName:       "Security Fixes",
		DeclarativeUsers: users,
		DeclarativeSrc:   map[string]model.ConfigSource{"owner": model.ConfigSourceYAML},
		DeclarativeOwner: []string{"owner"},
		OwnerSource:      model.ConfigSourceYAML,
		Auth:             authSvc,
		Mounts:           reg,
		Hub:              hub,
	})
	if err != nil {
		t.Fatal(err)
	}
	shareSvc := NewShareService(fsys, ShareServiceConfig{
		DataDir:        dataDir,
		MaxUploadBytes: 1024 * 1024,
		Mounts:         reg.ShareMounts,
		Authorizer:     peopleSvc,
	})
	trashSvc, err := NewTrashService(fsys, dataDir, reg, peopleSvc)
	if err != nil {
		t.Fatal(err)
	}

	// Create alice (edit Public & Team, view Private) and bob (no initial grants).
	if _, err := peopleSvc.CreatePerson(ctx, "owner", CreatePersonRequest{
		Username: "alice",
		Password: "alice-password-123",
		Confirm:  "alice-password-123",
		Role:     model.RoleMember,
		Grants: []model.GrantInput{
			{Path: "Media/Public", Level: model.GrantLevelEdit},
			{Path: "Media/Team", Level: model.GrantLevelEdit},
			{Path: "Media/Private", Level: model.GrantLevelView},
		},
	}); err != nil {
		t.Fatal(err)
	}
	if _, err := peopleSvc.CreatePerson(ctx, "owner", CreatePersonRequest{
		Username: "bob",
		Password: "bob-password-123",
		Confirm:  "bob-password-123",
		Role:     model.RoleMember,
	}); err != nil {
		t.Fatal(err)
	}

	// 2. Symlink in editable Public pointing to view-only Private must NOT borrow edit rights.
	if err := peopleSvc.CheckPath(ctx, "alice", "Media/Public/jump.txt", filepath.Join(privateDir, "secret.txt"), ActionEdit); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("expected ErrPermissionDenied writing through symlink to view-only Private, got %v", err)
	}

	// 3. View-only member cannot escalate a share link via Update or schedule DeleteOnExpiry.
	if _, err := shareSvc.Create(ctx, "alice", "Media/Private/secret.txt", ShareSettings{DeleteOnExpiry: true}, time.Now().Add(time.Hour)); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("expected ErrPermissionDenied for DeleteOnExpiry on view-only file, got %v", err)
	}
	privLink, err := shareSvc.Create(ctx, "alice", "Media/Private", ShareSettings{
		Permissions: model.SharePermissions{View: true, Download: true},
	}, time.Time{})
	if err != nil {
		t.Fatalf("create view-only share: %v", err)
	}
	if _, err := shareSvc.Update("alice", privLink.ID, ShareUpdateSettings{
		Permissions: model.SharePermissions{View: true, Download: true, Upload: true, Delete: true, Manage: true},
	}); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("expected ErrPermissionDenied escalating view-only link via Update, got %v", err)
	}

	// 4. Direct reshare loses access immediately when sender loses access.
	if _, err := peopleSvc.ShareWithPerson(ctx, "alice", "Media/Team", "bob", model.GrantLevelEdit, nil); err != nil {
		t.Fatalf("ShareWithPerson: %v", err)
	}
	if err := peopleSvc.CheckPath(ctx, "bob", "Media/Team/doc.txt", filepath.Join(teamDir, "doc.txt"), ActionEdit); err != nil {
		t.Fatalf("bob should have edit access while alice has it: %v", err)
	}
	// Downgrade/remove alice's Team grant.
	if _, err := peopleSvc.UpdatePerson(ctx, "owner", "alice", UpdatePersonRequest{
		DisplayName: "alice",
		Role:        model.RoleMember,
		Grants: []model.GrantInput{
			{Path: "Media/Public", Level: model.GrantLevelEdit},
			{Path: "Media/Private", Level: model.GrantLevelView},
		},
	}); err != nil {
		t.Fatal(err)
	}
	if err := peopleSvc.CheckPath(ctx, "bob", "Media/Team/doc.txt", filepath.Join(teamDir, "doc.txt"), ActionView); !errors.Is(err, ErrPermissionDenied) {
		t.Fatalf("bob must lose reshared access once alice loses Media/Team, got %v", err)
	}

	// 5. Member can restore a trashed granted folder root itself.
	moved, err := trashSvc.MoveToTrash(ctx, "alice", []string{"Media/Public"})
	if err != nil || len(moved.Items) != 1 {
		t.Fatalf("MoveToTrash Media/Public: items=%+v err=%v", moved, err)
	}
	if _, err := trashSvc.Restore(ctx, "alice", moved.Items[0].ID, model.TrashConflictFail); err != nil {
		t.Fatalf("alice must be able to restore her trashed granted folder root, got %v", err)
	}

	// 6. NormalizeGrantPath preserves meaningful trailing filename whitespace.
	if got := model.NormalizeGrantPath("Media/report "); got != "Media/report " {
		t.Fatalf("NormalizeGrantPath stripped whitespace: got %q", got)
	}

	// 7. Removed NAS mapping must NOT block a mapped owner from restoring a departed user's Trash item.
	departedFile := filepath.Join(mediaDir, "departed.txt")
	if err := os.WriteFile(departedFile, []byte("from departed"), 0o644); err != nil {
		t.Fatal(err)
	}
	nasMapped := map[string]bool{"owner": true, "alice": true}
	trashSvc.SetUserFiles(func(account string) (filesystem.FS, error) {
		if nasMapped[account] {
			return fsys, nil
		}
		return nil, ErrNoFileAccess
	})
	trashSvc.SetNASAccounts(func() []string {
		out := make([]string, 0, len(nasMapped))
		for u, ok := range nasMapped {
			if ok {
				out = append(out, u)
			}
		}
		return out
	})
	depMoved, err := trashSvc.MoveToTrash(ctx, "owner", []string{"Media/departed.txt"})
	if err != nil || len(depMoved.Items) != 1 {
		t.Fatalf("MoveToTrash departed.txt: %+v %v", depMoved, err)
	}
	// Simulate the item having been deleted by a former user whose NAS mapping is now removed.
	trashSvc.mu.Lock()
	rec := trashSvc.items[depMoved.Items[0].ID]
	rec.DeletedBy = "former-user"
	trashSvc.items[depMoved.Items[0].ID] = rec
	trashSvc.mu.Unlock()
	if _, err := trashSvc.Restore(ctx, "owner", depMoved.Items[0].ID, model.TrashConflictFail); err != nil {
		t.Fatalf("mapped owner must be able to restore a former unmapped user's Trash item, got %v", err)
	}

	// 8. Undeletable older Trash item occupying budget must NOT evict the brand-new item.
	if _, err := reg.UpdateTrashPolicy("Media", model.TrashPolicy{Enabled: true, MaxBytes: 100, RetentionDays: 30}); err != nil {
		t.Fatal(err)
	}
	trashSvc.SetUserFiles(nil)
	trashSvc.SetNASAccounts(nil)
	blockerDir := filepath.Join(mediaDir, "blocker-dir")
	if err := os.MkdirAll(blockerDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(blockerDir, "pad.bin"), make([]byte, 100), 0o644); err != nil {
		t.Fatal(err)
	}
	newKeepFile := filepath.Join(mediaDir, "keep-me.txt")
	if err := os.WriteFile(newKeepFile, []byte("0123456789"), 0o644); err != nil {
		t.Fatal(err)
	}
	// Put an older 100-byte item into Trash whose payload directory is locked against removal.
	oldMoved, err := trashSvc.MoveToTrash(ctx, "owner", []string{"Media/blocker-dir"})
	if err != nil || len(oldMoved.Items) != 1 {
		t.Fatalf("MoveToTrash blocker-dir: %+v %v", oldMoved, err)
	}
	trashSvc.mu.Lock()
	oldPayload := trashSvc.items[oldMoved.Items[0].ID].PayloadPath
	trashSvc.mu.Unlock()
	// Make payload unremovable by non-root (if running as non-root) and verify new file stays intact.
	if os.Geteuid() != 0 {
		if err := os.Chmod(oldPayload, 0o500); err != nil {
			t.Fatal(err)
		}
		defer os.Chmod(oldPayload, 0o700)
		keepRes, err := trashSvc.MoveToTrash(ctx, "owner", []string{"Media/keep-me.txt"})
		if err != nil {
			t.Fatalf("MoveToTrash keep-me.txt returned error: %v", err)
		}
		if len(keepRes.Items) != 0 || len(keepRes.RecoveryUnavailable) != 1 {
			t.Fatalf("expected RecoveryUnavailable when older Trash item cannot be evicted, got %+v", keepRes)
		}
		if _, err := os.Stat(newKeepFile); err != nil {
			t.Fatalf("new file must remain intact on disk when eviction fails: %v", err)
		}
	}

	// 9. Directory archives of a mount root must never include retained .boxbox-trash payloads.
	archive, err := prepareDirectoryArchive(ctx, fsys, mediaDir, mediaDir, NewArchiveTemps())
	if err != nil {
		t.Fatalf("prepareDirectoryArchive: %v", err)
	}
	for _, entry := range archive.plan.entries {
		if IsTrashReservedPath(entry.path) || IsTrashReservedPath(entry.archiveName) {
			t.Fatalf("archive leaked reserved Trash path: %+v", entry)
		}
	}
}
