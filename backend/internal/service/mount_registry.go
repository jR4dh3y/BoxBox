package service

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"os/user"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"
	"uuid"

	"github.com/jR4dh3y/BoxBox/backend/internal/config"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/websocket"
)

var (
	ErrConfigLocked      = errors.New("configuration item is managed declaratively and cannot be modified here")
	ErrMountNameConflict = errors.New("a storage root with that name already exists")
	ErrMountNotFound     = errors.New("storage root not found")
	ErrInvalidMountInput = errors.New("invalid storage root configuration")
)

type guiStorageStore struct {
	Version       int                          `json:"version"`
	Mounts        []model.MountPoint           `json:"mounts"`
	TrashPolicies map[string]model.TrashPolicy `json:"trashPolicies"`
}

type mountSnapshot struct {
	configured    []model.MountPoint
	effective     []model.MountPoint
	sources       map[string]model.ConfigSource
	conflicts     []model.ConfigConflict
	trashPolicies map[string]model.TrashPolicy
	lastRescanAt  time.Time
	version       uint64
}

// MountRegistry owns the live authorized storage roots, GUI overrides, atomic rescans,
// per-mount Trash policies, and Missing a drive? diagnostics.
type MountRegistry struct {
	fs                filesystem.FS
	dataDir           string
	storePath         string
	configFile        string
	allowRootMount    bool
	nasEnabled        bool
	declarativeMounts []model.MountPoint
	declarativeSrc    map[string]model.ConfigSource
	baseConflicts     []model.ConfigConflict
	guiMounts         []model.MountPoint
	trashPolicies     map[string]model.TrashPolicy
	hub               *websocket.Hub
	inContainer       func() bool
	readProcMounts    func() ([]systemMountInfo, error)

	mu   sync.Mutex
	snap atomic.Pointer[mountSnapshot]
}

// MountRegistryConfig configures the live MountRegistry.
type MountRegistryConfig struct {
	DataDir           string
	ConfigFile        string
	AllowRootMount    bool
	NASEnabled        bool
	DeclarativeMounts []model.MountPoint
	MountSources      map[string]model.ConfigSource
	BaseConflicts     []model.ConfigConflict
	Hub               *websocket.Hub
}

// NewMountRegistry loads persisted GUI mounts and Trash policies, reconciles them with
// declarative YAML/env mounts, and publishes the initial atomic mount snapshot.
func NewMountRegistry(fsys filesystem.FS, cfg MountRegistryConfig) (*MountRegistry, error) {
	if cfg.DataDir == "" {
		cfg.DataDir = config.DefaultDataDir
	}
	srcCopy := make(map[string]model.ConfigSource, len(cfg.MountSources))
	for k, v := range cfg.MountSources {
		srcCopy[k] = v
	}
	r := &MountRegistry{
		fs:                fsys,
		dataDir:           cfg.DataDir,
		storePath:         filepath.Join(cfg.DataDir, config.StorageMountsFileName),
		configFile:        cfg.ConfigFile,
		allowRootMount:    cfg.AllowRootMount,
		nasEnabled:        cfg.NASEnabled,
		declarativeMounts: slices.Clone(cfg.DeclarativeMounts),
		declarativeSrc:    srcCopy,
		baseConflicts:     slices.Clone(cfg.BaseConflicts),
		trashPolicies:     make(map[string]model.TrashPolicy),
		hub:               cfg.Hub,
		inContainer:       detectContainerRuntime,
		readProcMounts:    getSystemMountInfo,
	}
	if err := r.loadStoreLocked(); err != nil {
		return nil, err
	}
	r.rebuildSnapshotLocked(1)
	return r, nil
}

// EffectiveMounts returns the current atomic snapshot of active mounts (including discovered sub-mounts).
func (r *MountRegistry) EffectiveMounts() []model.MountPoint {
	s := r.snap.Load()
	if s == nil {
		return nil
	}
	return s.effective
}

// ShareMounts returns configured + effective mounts for share re-validation.
func (r *MountRegistry) ShareMounts() []model.MountPoint {
	s := r.snap.Load()
	if s == nil {
		return nil
	}
	out := make([]model.MountPoint, 0, len(s.configured)+len(s.effective))
	out = append(out, s.configured...)
	out = append(out, s.effective...)
	return out
}

// ConfiguredMounts returns the merged list of declarative and GUI roots.
func (r *MountRegistry) ConfiguredMounts() []model.MountPoint {
	s := r.snap.Load()
	if s == nil {
		return nil
	}
	return s.configured
}

// TrashPolicyFor returns the active Trash policy for a mount name.
func (r *MountRegistry) TrashPolicyFor(mountName string) model.TrashPolicy {
	s := r.snap.Load()
	if s != nil {
		if policy, ok := s.trashPolicies[mountName]; ok {
			return policy
		}
	}
	return model.DefaultTrashPolicy()
}

// Conflicts returns all non-secret storage configuration conflicts.
func (r *MountRegistry) Conflicts() []model.ConfigConflict {
	s := r.snap.Load()
	if s == nil {
		return nil
	}
	return slices.Clone(s.conflicts)
}

// Rescan atomically rescans only authorized roots and broadcasts the change so
// browse, search, jobs, and sharing observe the new snapshot together.
func (r *MountRegistry) Rescan(ctx context.Context) model.StorageRescanResponse {
	r.mu.Lock()
	prev := r.snap.Load()
	prevMap := make(map[string]model.MountPoint)
	if prev != nil {
		for _, m := range prev.effective {
			prevMap[m.Name] = m
		}
	}
	nextVersion := uint64(1)
	if prev != nil {
		nextVersion = prev.version + 1
	}
	next := r.rebuildSnapshotLocked(nextVersion)
	r.mu.Unlock()

	added := make([]string, 0)
	removed := make([]string, 0)
	updated := make([]string, 0)
	nextMap := make(map[string]model.MountPoint, len(next.effective))
	for _, m := range next.effective {
		nextMap[m.Name] = m
		old, existed := prevMap[m.Name]
		if !existed {
			added = append(added, m.Name)
		} else if old.Path != m.Path || old.ReadOnly != m.ReadOnly || old.Kind != m.Kind {
			updated = append(updated, m.Name)
		}
	}
	for name := range prevMap {
		if _, exists := nextMap[name]; !exists {
			removed = append(removed, name)
		}
	}
	slices.Sort(added)
	slices.Sort(removed)
	slices.Sort(updated)

	if r.hub != nil {
		r.hub.BroadcastStorageChanged(next.version)
	}

	summary := "Storage is up to date."
	if len(added)+len(removed)+len(updated) > 0 {
		parts := make([]string, 0, 3)
		if len(added) > 0 {
			parts = append(parts, fmt.Sprintf("%d added", len(added)))
		}
		if len(removed) > 0 {
			parts = append(parts, fmt.Sprintf("%d removed", len(removed)))
		}
		if len(updated) > 0 {
			parts = append(parts, fmt.Sprintf("%d updated", len(updated)))
		}
		summary = "Storage rescanned: " + strings.Join(parts, ", ") + "."
	}
	if added == nil {
		added = []string{}
	}
	if removed == nil {
		removed = []string{}
	}
	if updated == nil {
		updated = []string{}
	}
	return model.StorageRescanResponse{
		Overview: r.Overview(ctx, nil),
		Added:    added,
		Removed:  removed,
		Updated:  updated,
		Summary:  summary,
	}
}

// Overview inspects all authorized roots and reports their live accessibility,
// checked identity, config source/locks, conflicts, and Trash policies.
func (r *MountRegistry) Overview(ctx context.Context, identity *Identity) model.StorageOverviewResponse {
	s := r.snap.Load()
	checkedAs := describeCheckedIdentity(identity)
	roots := make([]model.StorageRootInfo, 0, len(s.effective))

	for _, mp := range s.effective {
		src := s.sources[mp.Name]
		if src == "" {
			src = model.ConfigSourceYAML
		}
		locked := src == model.ConfigSourceYAML || src == model.ConfigSourceEnv
		hint := r.configHintFor(src)
		conflictMsg := ""
		for _, c := range s.conflicts {
			if c.Kind == "mount" && c.Key == mp.Name {
				conflictMsg = c.Message
				break
			}
		}
		status, reason := r.probePathStatus(mp.Path, mp.ReadOnly)
		info := model.StorageRootInfo{
			Name:         mp.Name,
			Path:         mp.Path,
			Kind:         mp.Kind,
			ReadOnly:     mp.ReadOnly,
			AutoDiscover: mp.AutoDiscover,
			Status:       status,
			StatusReason: reason,
			CheckedAs:    checkedAs,
			Source:       src,
			Locked:       locked,
			ConfigHint:   hint,
			Conflict:     conflictMsg,
			TrashPolicy:  r.TrashPolicyFor(mp.Name),
		}
		if stats, err := getDiskUsage(mp.Path); err == nil {
			info.TotalBytes = stats.Total
			info.UsedBytes = stats.Used
			info.FreeBytes = stats.Free
		}
		roots = append(roots, info)
	}

	conflicts := slices.Clone(s.conflicts)
	if conflicts == nil {
		conflicts = []model.ConfigConflict{}
	}
	return model.StorageOverviewResponse{
		Roots:         roots,
		CheckedAs:     checkedAs,
		InContainer:   r.inContainer(),
		NASEnabled:    r.nasEnabled,
		Conflicts:     conflicts,
		LastRescanAt:  s.lastRescanAt,
		RescanVersion: s.version,
	}
}

// Subfolders lazily lists direct subfolders under an authorized virtual path,
// reporting Available, Read only, Permission denied, or Unavailable per row.
func (r *MountRegistry) Subfolders(ctx context.Context, virtualPath string) ([]model.StorageSubfolderEntry, error) {
	m := newMounts(r.fs, r.EffectiveMounts)
	mp, realPath, err := m.resolve(virtualPath, readExisting)
	if err != nil {
		return nil, err
	}
	entries, err := r.fs.ReadDir(realPath)
	if err != nil {
		if errors.Is(err, fs.ErrPermission) {
			return nil, ErrPermissionDenied
		}
		if errors.Is(err, fs.ErrNotExist) {
			return nil, ErrPathNotFound
		}
		return nil, err
	}
	cleanParent := model.NormalizeGrantPath(virtualPath)
	out := make([]model.StorageSubfolderEntry, 0, len(entries))
	for _, entry := range entries {
		name := entry.Name()
		if name == model.TrashStorageDirName {
			continue
		}
		if !entry.IsDir() {
			continue
		}
		childReal := filepath.Join(realPath, name)
		childVirtual := cleanParent + "/" + name
		status, reason := r.probePathStatus(childReal, mp.ReadOnly)
		readOnly := mp.ReadOnly || status == model.MountStatusReadOnly
		hasChildren := false
		if status != model.MountStatusPermissionDenied && status != model.MountStatusUnavailable {
			if sub, truncated, err := r.fs.ReadDirLimit(childReal, 32); err == nil {
				for _, se := range sub {
					if se.IsDir() && se.Name() != model.TrashStorageDirName {
						hasChildren = true
						break
					}
				}
				if !hasChildren && truncated {
					hasChildren = true
				}
			}
		}
		out = append(out, model.StorageSubfolderEntry{
			Name:         name,
			Path:         childVirtual,
			FullPath:     childReal,
			Status:       status,
			StatusReason: reason,
			ReadOnly:     readOnly,
			HasChildren:  hasChildren,
		})
	}
	slices.SortFunc(out, func(a, b model.StorageSubfolderEntry) int {
		return strings.Compare(strings.ToLower(a.Name), strings.ToLower(b.Name))
	})
	return out, nil
}

// AddGUIMount persists a new GUI-managed storage root and atomically updates active mounts.
func (r *MountRegistry) AddGUIMount(ctx context.Context, mp model.MountPoint) (*model.StorageRootInfo, error) {
	mp.Name = strings.TrimSpace(mp.Name)
	mp.Path = strings.TrimSpace(mp.Path)
	if mp.Name == "" || mp.Path == "" || strings.ContainsAny(mp.Name, "/\\") || mp.Name == "." || mp.Name == ".." {
		return nil, ErrInvalidMountInput
	}
	if !filepath.IsAbs(mp.Path) {
		return nil, ErrInvalidMountInput
	}
	if !r.allowRootMount && model.ResolvesToFilesystemRoot(mp.Path) {
		return nil, ErrInvalidMountInput
	}
	if mp.Kind == "" {
		mp.Kind = model.MountKindDrive
	}
	if mp.Kind != model.MountKindDrive && mp.Kind != model.MountKindPlace {
		return nil, ErrInvalidMountInput
	}

	r.mu.Lock()
	for _, decl := range r.declarativeMounts {
		if decl.Name == mp.Name {
			r.mu.Unlock()
			return nil, ErrConfigLocked
		}
	}
	for _, existing := range r.guiMounts {
		if existing.Name == mp.Name {
			r.mu.Unlock()
			return nil, ErrMountNameConflict
		}
	}
	prev := slices.Clone(r.guiMounts)
	r.guiMounts = append(r.guiMounts, mp)
	if err := r.saveStoreLocked(); err != nil {
		r.guiMounts = prev
		r.mu.Unlock()
		return nil, err
	}
	nextVer := r.snap.Load().version + 1
	r.rebuildSnapshotLocked(nextVer)
	r.mu.Unlock()

	if r.hub != nil {
		r.hub.BroadcastStorageChanged(nextVer)
	}
	overview := r.Overview(ctx, nil)
	for i := range overview.Roots {
		if overview.Roots[i].Name == mp.Name {
			root := overview.Roots[i]
			return &root, nil
		}
	}
	return nil, nil
}

// UpdateGUIMount updates a GUI-managed storage root. Declarative YAML/env roots are rejected as locked.
func (r *MountRegistry) UpdateGUIMount(ctx context.Context, name string, readOnly bool, autoDiscover bool, kind string) (*model.StorageRootInfo, error) {
	r.mu.Lock()
	for _, decl := range r.declarativeMounts {
		if decl.Name == name {
			r.mu.Unlock()
			return nil, ErrConfigLocked
		}
	}
	idx := -1
	for i, existing := range r.guiMounts {
		if existing.Name == name {
			idx = i
			break
		}
	}
	if idx < 0 {
		r.mu.Unlock()
		return nil, ErrMountNotFound
	}
	prev := slices.Clone(r.guiMounts)
	r.guiMounts[idx].ReadOnly = readOnly
	r.guiMounts[idx].AutoDiscover = autoDiscover
	if kind == model.MountKindDrive || kind == model.MountKindPlace {
		r.guiMounts[idx].Kind = kind
	}
	if err := r.saveStoreLocked(); err != nil {
		r.guiMounts = prev
		r.mu.Unlock()
		return nil, err
	}
	nextVer := r.snap.Load().version + 1
	r.rebuildSnapshotLocked(nextVer)
	r.mu.Unlock()

	if r.hub != nil {
		r.hub.BroadcastStorageChanged(nextVer)
	}
	overview := r.Overview(ctx, nil)
	for i := range overview.Roots {
		if overview.Roots[i].Name == name {
			root := overview.Roots[i]
			return &root, nil
		}
	}
	return nil, nil
}

// RemoveGUIMount deletes a GUI-managed storage root. Declarative YAML/env roots are rejected as locked.
func (r *MountRegistry) RemoveGUIMount(ctx context.Context, name string) error {
	r.mu.Lock()
	for _, decl := range r.declarativeMounts {
		if decl.Name == name {
			r.mu.Unlock()
			return ErrConfigLocked
		}
	}
	idx := -1
	for i, existing := range r.guiMounts {
		if existing.Name == name {
			idx = i
			break
		}
	}
	if idx < 0 {
		r.mu.Unlock()
		return ErrMountNotFound
	}
	prev := slices.Clone(r.guiMounts)
	r.guiMounts = slices.Delete(r.guiMounts, idx, idx+1)
	if err := r.saveStoreLocked(); err != nil {
		r.guiMounts = prev
		r.mu.Unlock()
		return err
	}
	nextVer := r.snap.Load().version + 1
	r.rebuildSnapshotLocked(nextVer)
	r.mu.Unlock()

	if r.hub != nil {
		r.hub.BroadcastStorageChanged(nextVer)
	}
	return nil
}

// UpdateTrashPolicy saves a per-mount Trash byte budget and retention period.
func (r *MountRegistry) UpdateTrashPolicy(mountName string, policy model.TrashPolicy) (model.TrashPolicy, error) {
	if policy.MaxBytes < 0 || policy.RetentionDays < 0 || policy.RetentionDays > 3650 {
		return model.TrashPolicy{}, ErrInvalidMountInput
	}
	r.mu.Lock()
	defer r.mu.Unlock()
	found := false
	for _, m := range r.snap.Load().effective {
		if m.Name == mountName {
			found = true
			break
		}
	}
	if !found {
		return model.TrashPolicy{}, ErrMountNotFound
	}
	prev, hadPrev := r.trashPolicies[mountName]
	r.trashPolicies[mountName] = policy
	if err := r.saveStoreLocked(); err != nil {
		if hadPrev {
			r.trashPolicies[mountName] = prev
		} else {
			delete(r.trashPolicies, mountName)
		}
		return model.TrashPolicy{}, err
	}
	nextVer := r.snap.Load().version + 1
	r.rebuildSnapshotLocked(nextVer)
	return policy, nil
}

// DiagnoseMissingDrive inspects why an expected folder or drive is not visible to BoxBox
// without requesting elevated privileges, host credentials, or a Docker socket.
func (r *MountRegistry) DiagnoseMissingDrive(req model.MissingDriveRequest, identity *Identity) model.MissingDriveDiagnostic {
	expected := strings.TrimSpace(req.ExpectedPath)
	if expected == "" {
		expected = "/media/drive"
	}
	hostPath := strings.TrimSpace(req.HostPath)
	if hostPath == "" {
		hostPath = expected
	}
	mountName := strings.TrimSpace(req.MountName)
	if mountName == "" {
		base := filepath.Base(filepath.Clean(expected))
		if base == "" || base == "." || base == string(filepath.Separator) {
			base = "Storage"
		}
		mountName = base
	}
	checkedAs := describeCheckedIdentity(identity)
	inContainer := r.inContainer()
	// The API process probes the path. NAS workers may have different write access.
	status, statusReason := r.probePathStatus(expected, false)

	findings := make([]model.DiagnosticFinding, 0, 4)

	// 1. Permissions finding
	switch status {
	case model.MountStatusPermissionDenied:
		findings = append(findings, model.DiagnosticFinding{
			Category: "permissions",
			Title:    "Permissions check",
			Status:   "likely",
			Summary:  fmt.Sprintf("The path exists, but %s cannot read it.", checkedAs),
			Details:  fmt.Sprintf("Grant read (and execute/traverse on parent directories) for %s, then run Recheck.", checkedAs),
		})
	case model.MountStatusReadOnly:
		findings = append(findings, model.DiagnosticFinding{
			Category: "permissions",
			Title:    "Permissions check",
			Status:   "ok",
			Summary:  fmt.Sprintf("%s can read this folder but cannot write to it.", checkedAs),
			Details:  statusReason,
		})
	case model.MountStatusAvailable:
		findings = append(findings, model.DiagnosticFinding{
			Category: "permissions",
			Title:    "Permissions check",
			Status:   "ok",
			Summary:  fmt.Sprintf("BoxBox can already read and write %s as %s.", expected, checkedAs),
			Details:  "Add it as a BoxBox mount point. Rescan only refreshes existing storage roots.",
		})
	default:
		findings = append(findings, model.DiagnosticFinding{
			Category: "permissions",
			Title:    "Permissions check",
			Status:   "uncertain",
			Summary:  fmt.Sprintf("BoxBox cannot see %s as %s.", expected, checkedAs),
			Details:  "Either the folder does not exist at this path, a parent directory blocks traversal, or it is outside the container.",
		})
	}

	// 2. Missing container bind finding
	if inContainer {
		if status == model.MountStatusUnavailable {
			findings = append(findings, model.DiagnosticFinding{
				Category: "container_bind",
				Title:    "Container bind mount",
				Status:   "likely",
				Summary:  "BoxBox is running inside a container and cannot see host drives that are not bind-mounted.",
				Details:  "Add the bind mount to compose.yaml and recreate the container with `docker compose up -d boxbox` (a restart alone does not apply a new bind).",
			})
		} else {
			findings = append(findings, model.DiagnosticFinding{
				Category: "container_bind",
				Title:    "Container bind mount",
				Status:   "ok",
				Summary:  "The expected path is present inside the container filesystem.",
			})
		}
	} else {
		findings = append(findings, model.DiagnosticFinding{
			Category: "container_bind",
			Title:    "Container bind mount",
			Status:   "ok",
			Summary:  "BoxBox does not appear to be running inside a container, so container bind mounts are not required.",
		})
	}

	// 3. Nested mount added after start
	nestedFinding := model.DiagnosticFinding{
		Category: "nested_mount",
		Title:    "Nested mount added after start",
		Status:   "possible",
		Summary:  "If a USB or network drive was mounted under a parent folder after startup, bind propagation must allow it.",
		Details:  "On Linux Docker hosts, bind the parent with `:rslave` (for example `/media:/media:rslave`), then click Rescan.",
	}
	if mounts, err := r.readProcMounts(); err == nil {
		cleanExpected := filepath.Clean(expected)
		for _, m := range mounts {
			if m.MountPoint == cleanExpected {
				nestedFinding.Status = "ok"
				nestedFinding.Summary = fmt.Sprintf("A mounted filesystem (%s) is already visible at %s.", m.FSType, cleanExpected)
				nestedFinding.Details = "Run Rescan to refresh BoxBox's authorized storage roots."
				break
			}
		}
	}
	findings = append(findings, nestedFinding)

	// 4. Explicit uncertainty note
	if status == model.MountStatusUnavailable {
		findings = append(findings, model.DiagnosticFinding{
			Category: "uncertainty",
			Title:    "What BoxBox cannot verify",
			Status:   "uncertain",
			Summary:  "BoxBox never reads host disks outside its mount namespace or asks for root/Docker socket access.",
			Details:  "Confirm the exact host path on the server before applying the generated Compose and config.yaml snippets.",
		})
	}

	composePreview := buildComposePreview(hostPath, expected, req.ReadOnly)
	configPreview := buildBoxBoxConfigPreview(mountName, expected, req.ReadOnly)

	nextSteps := []string{
		"Review the permissions of " + hostPath + " for " + checkedAs + ".",
	}
	if inContainer {
		nextSteps = append(nextSteps,
			"Update your Compose volume bind and BoxBox config.yaml using the previews below.",
			"Apply the new bind from your deployment directory with: docker compose up -d boxbox (a restart alone does not apply a changed bind).",
		)
	} else {
		nextSteps = append(nextSteps,
			"Add the mount_points entry to your BoxBox config.yaml (or add a GUI root if you prefer GUI management).",
		)
	}
	nextSteps = append(nextSteps,
		"If you edited config.yaml, restart BoxBox to load the changes.",
		"Return here and click Recheck or Rescan to verify the folder is available.",
	)

	return model.MissingDriveDiagnostic{
		ExpectedPath:   expected,
		HostPath:       hostPath,
		MountName:      mountName,
		CheckedAs:      checkedAs,
		InContainer:    inContainer,
		PathStatus:     status,
		StatusReason:   statusReason,
		Findings:       findings,
		ComposePreview: composePreview,
		ConfigPreview:  configPreview,
		NextSteps:      nextSteps,
	}
}

func buildComposePreview(hostPath, containerPath string, readOnly bool) string {
	mode := "rslave"
	if readOnly {
		mode = "ro,rslave"
	}
	bind := fmt.Sprintf("%s:%s:%s", hostPath, containerPath, mode)
	return fmt.Sprintf("services:\n  boxbox:\n    volumes:\n      - %s", strconv.Quote(bind))
}

func buildBoxBoxConfigPreview(mountName, containerPath string, readOnly bool) string {
	return fmt.Sprintf("mount_points:\n  - name: %s\n    path: %s\n    read_only: %t", strconv.Quote(mountName), strconv.Quote(containerPath), readOnly)
}

func (r *MountRegistry) probePathStatus(path string, configuredReadOnly bool) (model.MountStatus, string) {
	info, err := r.fs.Stat(path)
	if err != nil {
		if errors.Is(err, fs.ErrPermission) || errors.Is(err, syscall.EACCES) || errors.Is(err, syscall.EPERM) {
			return model.MountStatusPermissionDenied, "Permission denied by the filesystem."
		}
		if errors.Is(err, fs.ErrNotExist) || errors.Is(err, syscall.ENOENT) {
			return model.MountStatusUnavailable, "Directory does not exist or is not mounted inside BoxBox."
		}
		return model.MountStatusUnavailable, err.Error()
	}
	if !info.IsDir() {
		return model.MountStatusUnavailable, "Path exists but is not a directory."
	}
	if _, _, err := r.fs.ReadDirLimit(path, 1); err != nil {
		if errors.Is(err, fs.ErrPermission) || errors.Is(err, syscall.EACCES) || errors.Is(err, syscall.EPERM) {
			return model.MountStatusPermissionDenied, "Directory cannot be listed by this runtime identity."
		}
		return model.MountStatusUnavailable, err.Error()
	}
	if configuredReadOnly {
		return model.MountStatusReadOnly, "Configured as read-only in BoxBox."
	}
	if !isDirectoryWritable(path) {
		return model.MountStatusReadOnly, "Filesystem or permissions only allow reading."
	}
	return model.MountStatusAvailable, ""
}

func describeCheckedIdentity(identity *Identity) string {
	if identity != nil {
		return fmt.Sprintf("NAS worker uid %d / gid %d", identity.UID, identity.GID)
	}
	uid := os.Geteuid()
	gid := os.Getegid()
	if u, err := user.LookupId(strconv.Itoa(uid)); err == nil && u.Username != "" {
		return fmt.Sprintf("%s (uid %d, gid %d)", u.Username, uid, gid)
	}
	return fmt.Sprintf("uid %d, gid %d", uid, gid)
}

func detectContainerRuntime() bool {
	if _, err := os.Stat("/.dockerenv"); err == nil {
		return true
	}
	if _, err := os.Stat("/run/.containerenv"); err == nil {
		return true
	}
	if data, err := os.ReadFile("/proc/1/cgroup"); err == nil {
		text := string(data)
		if strings.Contains(text, "docker") || strings.Contains(text, "containerd") || strings.Contains(text, "kubepods") || strings.Contains(text, "podman") {
			return true
		}
	}
	return false
}

func (r *MountRegistry) configHintFor(src model.ConfigSource) string {
	switch src {
	case model.ConfigSourceYAML:
		if r.configFile != "" {
			return "Edit mount_points in " + r.configFile + " and restart BoxBox."
		}
		return "Edit mount_points in config.yaml and restart BoxBox."
	case model.ConfigSourceEnv:
		return "Edit the environment configuration in your deployment (for example compose.yaml) and recreate the container."
	default:
		return ""
	}
}

func (r *MountRegistry) rebuildSnapshotLocked(version uint64) *mountSnapshot {
	sources := make(map[string]model.ConfigSource)
	conflicts := slices.Clone(r.baseConflicts)
	merged := make([]model.MountPoint, 0, len(r.declarativeMounts)+len(r.guiMounts))
	declNames := make(map[string]model.ConfigSource, len(r.declarativeMounts))

	for _, mp := range r.declarativeMounts {
		src := r.declarativeSrc[mp.Name]
		if src == "" {
			src = model.ConfigSourceYAML
		}
		declNames[mp.Name] = src
		sources[mp.Name] = src
		merged = append(merged, mp)
	}
	for _, mp := range r.guiMounts {
		if declSrc, exists := declNames[mp.Name]; exists {
			conflicts = append(conflicts, model.ConfigConflict{
				Kind:    "mount",
				Key:     mp.Name,
				Sources: []string{string(declSrc), string(model.ConfigSourceGUI)},
				Winner:  string(declSrc),
				Message: fmt.Sprintf("Mount %q exists in both %s and GUI storage; %s takes precedence.", mp.Name, declSrc, declSrc),
			})
			continue
		}
		sources[mp.Name] = model.ConfigSourceGUI
		merged = append(merged, mp)
	}
	classified := model.ClassifyMountPoints(merged)
	effective := DiscoverMountPoints(r.fs, classified)
	for _, em := range effective {
		if _, ok := sources[em.Name]; !ok {
			// Inherit source from parent auto-discover root when possible.
			inherited := model.ConfigSourceYAML
			for _, cm := range classified {
				if cm.AutoDiscover && strings.HasPrefix(em.Path, filepath.Clean(cm.Path)+string(filepath.Separator)) {
					if s, ok := sources[cm.Name]; ok {
						inherited = s
					}
					break
				}
			}
			sources[em.Name] = inherited
		}
	}
	policies := make(map[string]model.TrashPolicy, len(r.trashPolicies))
	for k, v := range r.trashPolicies {
		policies[k] = v
	}
	snap := &mountSnapshot{
		configured:    classified,
		effective:     effective,
		sources:       sources,
		conflicts:     conflicts,
		trashPolicies: policies,
		lastRescanAt:  time.Now().UTC(),
		version:       version,
	}
	r.snap.Store(snap)
	return snap
}

func (r *MountRegistry) loadStoreLocked() error {
	info, err := r.fs.Lstat(r.storePath)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		return fmt.Errorf("inspect storage store: %w", err)
	}
	if !info.Mode().IsRegular() {
		return errors.New("storage store is not a regular file")
	}
	file, err := r.fs.Open(r.storePath)
	if err != nil {
		return fmt.Errorf("open storage store: %w", err)
	}
	defer file.Close()
	var store guiStorageStore
	if err := json.NewDecoder(file).Decode(&store); err != nil {
		return fmt.Errorf("decode storage store: %w", err)
	}
	r.guiMounts = store.Mounts
	if store.TrashPolicies != nil {
		r.trashPolicies = store.TrashPolicies
	}
	return nil
}

func (r *MountRegistry) saveStoreLocked() error {
	dir := filepath.Dir(r.storePath)
	if err := r.fs.MkdirAll(dir, 0o700); err != nil {
		return err
	}
	tmp := r.storePath + ".tmp." + uuid.New().String()
	f, err := r.fs.OpenFile(tmp, os.O_WRONLY|os.O_CREATE|os.O_EXCL, 0o600)
	if err != nil {
		return err
	}
	ok := false
	defer func() {
		if !ok {
			_ = r.fs.Remove(tmp)
		}
	}()
	payload := guiStorageStore{
		Version:       1,
		Mounts:        r.guiMounts,
		TrashPolicies: r.trashPolicies,
	}
	if err := json.NewEncoder(f).Encode(payload); err != nil {
		_ = f.Close()
		return err
	}
	if err := f.Sync(); err != nil {
		_ = f.Close()
		return err
	}
	if err := f.Close(); err != nil {
		return err
	}
	if err := r.fs.Rename(tmp, r.storePath); err != nil {
		return err
	}
	ok = true
	_ = syncDirectory(r.fs, dir)
	return nil
}
