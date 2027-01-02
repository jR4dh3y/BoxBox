package config

import (
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/spf13/viper"
)

// MigrationWarning describes a deprecated deployment input detected while
// loading configuration.
type MigrationWarning struct {
	Legacy      string
	Replacement string
	Message     string
}

// LoadResult contains the loaded config and any non-fatal migration warnings.
type LoadResult struct {
	Config   *model.ServerConfig
	Warnings []MigrationWarning
	// SavedAdmin is set when the only password account came from the data directory.
	SavedAdmin string
	// ConfigFile is the path of the YAML file that was read, if any.
	ConfigFile string
	// UserSources records where each declarative or setup user came from (yaml, env, setup).
	UserSources map[string]model.ConfigSource
	// MountSources records where each declarative mount came from (yaml, env).
	MountSources map[string]model.ConfigSource
	// OwnerSource records where explicit owners came from (yaml, env, or empty).
	OwnerSource model.ConfigSource
	// Conflicts reports non-secret declarative precedence conflicts detected at load time.
	Conflicts []model.ConfigConflict
}

type envAlias struct {
	Key         string
	Legacy      string
	Replacement string
}

type configSearchPath struct {
	Path        string
	Legacy      bool
	Replacement string
}

var scalarEnvAliases = []envAlias{
	{Key: "jwt_secret", Legacy: "FM_JWT_SECRET", Replacement: "BOXBOX_JWT_SECRET"},
	{Key: "port", Legacy: "FM_PORT", Replacement: "BOXBOX_PORT"},
	{Key: "host", Legacy: "FM_HOST", Replacement: "BOXBOX_HOST"},
	{Key: "rate_limit_rps", Legacy: "FM_RATE_LIMIT_RPS", Replacement: "BOXBOX_RATE_LIMIT_RPS"},
	{Key: "max_upload_mb", Legacy: "FM_MAX_UPLOAD_MB", Replacement: "BOXBOX_MAX_UPLOAD_MB"},
	{Key: "chunk_size_mb", Legacy: "FM_CHUNK_SIZE_MB", Replacement: "BOXBOX_CHUNK_SIZE_MB"},
}

var defaultConfigSearchPaths = []configSearchPath{
	{Path: "."},
	{Path: "./config"},
	{Path: "/etc/boxbox"},
	{Path: "/etc/filemanager", Legacy: true, Replacement: "/etc/boxbox/config.yaml"},
}

// Load reads configuration from file and environment variables
func Load(configPath string) (*model.ServerConfig, error) {
	result, err := LoadWithReport(configPath, false)
	if err != nil {
		return nil, err
	}
	return result.Config, nil
}

// LoadWithReport reads configuration from file and environment variables,
// returning deprecated migration inputs that should be surfaced to operators.
// Local identity modes discard OIDC settings before validation.
func LoadWithReport(configPath string, localIdentity bool) (*LoadResult, error) {
	return loadWithReport(configPath, defaultConfigSearchPaths, localIdentity)
}

func loadWithReport(configPath string, searchPaths []configSearchPath, localIdentity bool) (*LoadResult, error) {
	v := viper.New()
	warnings := make([]MigrationWarning, 0)

	// Set defaults
	v.SetDefault("port", 8080)
	v.SetDefault("host", "0.0.0.0")
	v.SetDefault("max_upload_mb", DefaultMaxUploadMB) // 10GB default
	v.SetDefault("chunk_size_mb", DefaultChunkSizeMB)
	v.SetDefault("rate_limit_rps", 2.0)
	v.SetDefault("data_dir", DefaultDataDir)
	v.SetDefault("oidc.provider_name", "SSO")
	v.SetDefault("oidc.username_claim", "preferred_username")
	v.SetDefault("oidc.scopes", []string{"openid", "profile", "email"})
	v.SetDefault("nas.service_uid", DefaultNASServiceID)
	v.SetDefault("nas.service_gid", DefaultNASServiceID)

	if configPath == "" {
		configPath = os.Getenv("CONFIG_PATH")
	}

	// Config file settings
	if configPath != "" {
		v.SetConfigFile(configPath)
		if isDefaultLegacyConfigFile(configPath) {
			warnings = append(warnings, configPathWarning(configPath, "/etc/boxbox/config.yaml"))
		}
	} else {
		v.SetConfigName("config")
		v.SetConfigType("yaml")
		for _, searchPath := range searchPaths {
			v.AddConfigPath(searchPath.Path)
		}
	}

	// Environment variable settings
	v.SetEnvPrefix("BOXBOX")
	v.SetEnvKeyReplacer(strings.NewReplacer(".", "_"))
	v.AutomaticEnv()

	for _, key := range []string{
		"jwt_secret",
		"port",
		"host",
		"server_name",
		"rate_limit_rps",
		"max_upload_mb",
		"chunk_size_mb",
		"data_dir",
		"allow_root_mount",
		"public_url",
		"oidc.issuer_url",
		"oidc.client_id",
		"oidc.client_secret",
		"oidc.redirect_url",
		"oidc.provider_name",
		"oidc.username_claim",
		"oidc.disable_password_login",
		"nas.service_uid",
		"nas.service_gid",
		"catalog.poll_minutes",
		"processing.provider",
		"processing.endpoint",
		"processing.embed_model",
		"processing.read_model",
		"processing.api_key",
		"processing.monthly_requests",
		"processing.monthly_tokens",
	} {
		if err := v.BindEnv(key); err != nil {
			return nil, fmt.Errorf("bind environment variable %q: %w", key, err)
		}
	}

	for _, alias := range scalarEnvAliases {
		if legacyValue, ok := os.LookupEnv(alias.Legacy); ok {
			warnings = append(warnings, envWarning(alias.Legacy, alias.Replacement))
			if _, replacementSet := os.LookupEnv(alias.Replacement); !replacementSet {
				v.Set(alias.Key, legacyValue)
			}
		}
	}

	// Read config file
	if err := v.ReadInConfig(); err != nil {
		if _, ok := err.(viper.ConfigFileNotFoundError); !ok {
			return nil, fmt.Errorf("error reading config file: %w", err)
		}
		// Config file not found is okay, we'll use defaults and env vars
	} else if configPath == "" {
		warnings = append(warnings, configSearchWarnings(v.ConfigFileUsed(), searchPaths)...)
	}

	source := v
	if localIdentity {
		// Drop OIDC before decoding so invalid values in ignored settings cannot fail local startup.
		settings := v.AllSettings()
		delete(settings, "oidc")
		source = viper.New()
		if err := source.MergeConfigMap(settings); err != nil {
			return nil, fmt.Errorf("error unmarshaling config: %w", err)
		}
	}
	var cfg model.ServerConfig
	if err := source.Unmarshal(&cfg); err != nil {
		return nil, fmt.Errorf("error unmarshaling config: %w", err)
	}
	if err := resolveMountPointPaths(cfg.MountPoints, v.ConfigFileUsed()); err != nil {
		return nil, err
	}
	cfg.MountPoints = model.ClassifyMountPoints(cfg.MountPoints)

	// Track declarative sources and non-secret conflicts between YAML and environment variables.
	userSources := make(map[string]model.ConfigSource)
	mountSources := make(map[string]model.ConfigSource)
	var conflicts []model.ConfigConflict
	var ownerSource model.ConfigSource
	if len(cfg.Owners) > 0 {
		ownerSource = model.ConfigSourceYAML
	}
	for _, mp := range cfg.MountPoints {
		if mp.Name != "" {
			mountSources[mp.Name] = model.ConfigSourceYAML
		}
	}

	// Parse BOXBOX_USERS_* environment variables into the Users map.
	// Viper's AutomaticEnv doesn't handle map types from env vars like BOXBOX_USERS_username=password.
	if cfg.Users == nil {
		cfg.Users = make(map[string]string)
	}
	yamlUsers := make(map[string]bool, len(cfg.Users))
	for username := range cfg.Users {
		yamlUsers[username] = true
		userSources[username] = model.ConfigSourceYAML
	}
	applyLegacyUserEnv(&cfg, &warnings)
	for _, env := range os.Environ() {
		if strings.HasPrefix(env, "FM_USERS_") {
			parts := strings.SplitN(env, "=", 2)
			if len(parts) == 2 && parts[0] != "FM_USERS_" && parts[1] != "" {
				username := strings.TrimPrefix(parts[0], "FM_USERS_")
				if yamlUsers[username] {
					conflicts = append(conflicts, model.ConfigConflict{
						Kind:    "user",
						Key:     username,
						Sources: []string{string(model.ConfigSourceYAML), string(model.ConfigSourceEnv)},
						Winner:  string(model.ConfigSourceEnv),
						Message: fmt.Sprintf("User %q is defined in both YAML and environment; the environment definition takes precedence.", username),
					})
				}
				userSources[username] = model.ConfigSourceEnv
			}
		}
	}
	for _, env := range os.Environ() {
		if strings.HasPrefix(env, "BOXBOX_USERS_") {
			parts := strings.SplitN(env, "=", 2)
			if len(parts) == 2 {
				username := strings.TrimPrefix(parts[0], "BOXBOX_USERS_")
				password := parts[1]
				if username != "" && password != "" {
					if yamlUsers[username] {
						conflicts = append(conflicts, model.ConfigConflict{
							Kind:    "user",
							Key:     username,
							Sources: []string{string(model.ConfigSourceYAML), string(model.ConfigSourceEnv)},
							Winner:  string(model.ConfigSourceEnv),
							Message: fmt.Sprintf("User %q is defined in both YAML and environment; BOXBOX_USERS_%s takes precedence.", username, username),
						})
					}
					cfg.Users[username] = password
					userSources[username] = model.ConfigSourceEnv
				}
			}
		}
	}
	if owners := os.Getenv("BOXBOX_OWNERS"); owners != "" {
		if len(cfg.Owners) > 0 {
			conflicts = append(conflicts, model.ConfigConflict{
				Kind:    "owner",
				Key:     "owners",
				Sources: []string{string(model.ConfigSourceYAML), string(model.ConfigSourceEnv)},
				Winner:  string(model.ConfigSourceEnv),
				Message: "Owners are configured in both YAML and BOXBOX_OWNERS; BOXBOX_OWNERS takes precedence.",
			})
		}
		cfg.Owners = splitEnvList(owners)
		ownerSource = model.ConfigSourceEnv
	}

	if err := applyNASIdentityEnv(&cfg); err != nil {
		return nil, err
	}
	switch {
	case os.Getenv("BOXBOX_PROCESSING_PROVIDER") != "":
		cfg.Processing.Source = model.ConfigSourceEnv
	case cfg.Processing.Provider != "":
		cfg.Processing.Source = model.ConfigSourceYAML
	}

	if origins, ok := os.LookupEnv("FM_ALLOWED_ORIGINS"); ok {
		warnings = append(warnings, envWarning("FM_ALLOWED_ORIGINS", "BOXBOX_ALLOWED_ORIGINS"))
		if _, replacementSet := os.LookupEnv("BOXBOX_ALLOWED_ORIGINS"); !replacementSet {
			cfg.AllowedOrigins = splitEnvList(origins)
		}
	}

	if origins := os.Getenv("BOXBOX_ALLOWED_ORIGINS"); origins != "" {
		cfg.AllowedOrigins = splitEnvList(origins)
	}
	if proxies := os.Getenv("BOXBOX_TRUSTED_PROXIES"); proxies != "" {
		cfg.TrustedProxies = splitEnvList(proxies)
	}
	if users := os.Getenv("BOXBOX_OIDC_USERS"); users != "" {
		cfg.OIDC.Users = splitEnvList(users)
	}
	if scopes := os.Getenv("BOXBOX_OIDC_SCOPES"); scopes != "" {
		cfg.OIDC.Scopes = splitEnvList(scopes)
	}

	if localIdentity {
		// Local modes have no external callback and never use provider credentials.
		cfg.OIDC = model.OIDCConfig{}
	}
	// A configured hash is the account list. The saved setup account fills in
	// only when nothing was configured. In NAS mode the API reads it after handoff. The supervisor
	// runs as root without DAC_OVERRIDE and cannot open the runtime user's file.
	var savedAdmin string
	if len(cfg.Users) == 0 && !cfg.NAS.Enabled() {
		dataDir := cfg.DataDir
		if dataDir == "" {
			dataDir = DefaultDataDir
		}
		account, found, err := readAdminAccount(dataDir)
		if err != nil {
			return nil, err
		}
		if found {
			cfg.Users = map[string]string{account.Username: account.PasswordHash}
			savedAdmin = account.Username
			userSources[account.Username] = model.ConfigSourceSetup
		}
	}
	for _, username := range cfg.OIDC.Users {
		if _, exists := userSources[username]; !exists {
			if os.Getenv("BOXBOX_OIDC_USERS") != "" {
				userSources[username] = model.ConfigSourceEnv
			} else {
				userSources[username] = model.ConfigSourceYAML
			}
		}
	}
	if err := cfg.Validate(); err != nil {
		return nil, err
	}
	cfg.PublicURL = strings.TrimSuffix(cfg.PublicURL, "/")

	// Resolve once before filesystem adapters interpret persistence paths.
	if cfg.DataDir == "" {
		cfg.DataDir = DefaultDataDir
	}
	dataDir, err := filepath.Abs(cfg.DataDir)
	if err != nil {
		return nil, fmt.Errorf("resolve data directory: %w", err)
	}
	resolvedDataDir, err := filepath.EvalSymlinks(dataDir)
	if err != nil {
		if !os.IsNotExist(err) {
			return nil, fmt.Errorf("resolve data directory: %w", err)
		}
		resolvedDataDir = dataDir
	}
	if filepath.Dir(resolvedDataDir) == resolvedDataDir {
		return nil, fmt.Errorf("data_dir must not be a filesystem root; use a dedicated directory")
	}
	cfg.DataDir = dataDir

	return &LoadResult{
		Config:       &cfg,
		Warnings:     warnings,
		SavedAdmin:   savedAdmin,
		ConfigFile:   v.ConfigFileUsed(),
		UserSources:  userSources,
		MountSources: mountSources,
		OwnerSource:  ownerSource,
		Conflicts:    conflicts,
	}, nil
}

// resolveMountPointPaths turns relative mount paths into absolute paths anchored
// at the config file's directory (or the current directory if none was read),
// before validation and filesystem adapters reject ".." components or prepend "/".
func resolveMountPointPaths(mounts []model.MountPoint, configFile string) error {
	baseDir := ""
	if configFile != "" {
		absConfig, err := filepath.Abs(configFile)
		if err != nil {
			return fmt.Errorf("resolve config path: %w", err)
		}
		baseDir = filepath.Dir(absConfig)
	}

	for i := range mounts {
		path := mounts[i].Path
		if path == "" || filepath.IsAbs(path) {
			continue
		}
		if baseDir != "" {
			path = filepath.Join(baseDir, path)
		}
		absPath, err := filepath.Abs(path)
		if err != nil {
			return fmt.Errorf("resolve mount_point[%d].path: %w", i, err)
		}
		mounts[i].Path = absPath
	}
	return nil
}

func splitEnvList(value string) []string {
	parts := strings.Split(value, ",")
	result := make([]string, 0, len(parts))
	for _, part := range parts {
		trimmed := strings.TrimSpace(part)
		if trimmed != "" {
			result = append(result, trimmed)
		}
	}
	return result
}

// applyNASIdentityEnv reads BOXBOX_NAS_IDENTITY_<user>=uid:gid[:group,group].
func applyNASIdentityEnv(cfg *model.ServerConfig) error {
	const prefix = "BOXBOX_NAS_IDENTITY_"
	for _, env := range os.Environ() {
		name, value, ok := strings.Cut(env, "=")
		if !ok || !strings.HasPrefix(name, prefix) {
			continue
		}
		username := strings.TrimPrefix(name, prefix)
		identity, err := parseNASIdentity(value)
		if username == "" || err != nil {
			return fmt.Errorf("%s must be uid:gid or uid:gid:group,group: %v", name, err)
		}
		if cfg.NAS.Identities == nil {
			cfg.NAS.Identities = make(map[string]model.NASIdentity)
		}
		cfg.NAS.Identities[username] = identity
	}
	return nil
}

func parseNASIdentity(value string) (model.NASIdentity, error) {
	parts := strings.Split(value, ":")
	if len(parts) < 2 || len(parts) > 3 {
		return model.NASIdentity{}, fmt.Errorf("got %q", value)
	}
	ids := make([]uint32, 0, 2)
	for _, part := range parts[:2] {
		id, err := strconv.ParseUint(part, 10, 32)
		if err != nil {
			return model.NASIdentity{}, err
		}
		ids = append(ids, uint32(id))
	}
	identity := model.NASIdentity{UID: ids[0], GID: ids[1]}
	if len(parts) == 3 && parts[2] != "" {
		for _, part := range strings.Split(parts[2], ",") {
			group, err := strconv.ParseUint(strings.TrimSpace(part), 10, 32)
			if err != nil {
				return model.NASIdentity{}, err
			}
			identity.Groups = append(identity.Groups, uint32(group))
		}
	}
	return identity, nil
}

func applyLegacyUserEnv(cfg *model.ServerConfig, warnings *[]MigrationWarning) {
	replacementUsers := make(map[string]bool)
	for _, env := range os.Environ() {
		if strings.HasPrefix(env, "BOXBOX_USERS_") {
			parts := strings.SplitN(env, "=", 2)
			if len(parts) == 2 {
				username := strings.TrimPrefix(parts[0], "BOXBOX_USERS_")
				replacementUsers[username] = true
			}
		}
	}

	for _, env := range os.Environ() {
		if strings.HasPrefix(env, "FM_USERS_") {
			parts := strings.SplitN(env, "=", 2)
			if len(parts) != 2 {
				continue
			}
			username := strings.TrimPrefix(parts[0], "FM_USERS_")
			legacy := "FM_USERS_" + username
			replacement := "BOXBOX_USERS_" + username
			*warnings = append(*warnings, envWarning(legacy, replacement))

			password := parts[1]
			if username != "" && password != "" && !replacementUsers[username] {
				cfg.Users[username] = password
			}
		}
	}
}

func configSearchWarnings(usedConfigPath string, searchPaths []configSearchPath) []MigrationWarning {
	if usedConfigPath == "" {
		return nil
	}

	usedDir := filepath.Clean(filepath.Dir(usedConfigPath))
	warnings := make([]MigrationWarning, 0, 1)
	for _, searchPath := range searchPaths {
		if !searchPath.Legacy {
			continue
		}
		if filepath.Clean(searchPath.Path) == usedDir {
			legacy := filepath.Join(searchPath.Path, "config.yaml")
			warnings = append(warnings, configPathWarning(legacy, searchPath.Replacement))
		}
	}
	return warnings
}

func isDefaultLegacyConfigFile(path string) bool {
	return filepath.Clean(path) == filepath.Clean("/etc/filemanager/config.yaml")
}

func envWarning(legacy, replacement string) MigrationWarning {
	return MigrationWarning{
		Legacy:      legacy,
		Replacement: replacement,
		Message: fmt.Sprintf(
			"Detected deprecated FileManager migration input: %s. Rename it to %s. %s takes precedence when both are set.",
			legacy,
			replacement,
			replacement,
		),
	}
}

func configPathWarning(legacy, replacement string) MigrationWarning {
	return MigrationWarning{
		Legacy:      legacy,
		Replacement: replacement,
		Message: fmt.Sprintf(
			"Detected deprecated FileManager config path: %s. Move it to %s.",
			legacy,
			replacement,
		),
	}
}
