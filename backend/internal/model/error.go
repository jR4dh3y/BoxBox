package model

// ErrorResponse represents a standard API error response
type ErrorResponse struct {
	Error   string `json:"error"`
	Code    string `json:"code"`
	Details string `json:"details,omitempty"`
}

// Error codes for API responses
const (
	ErrCodeNotFound                = "NOT_FOUND"
	ErrCodeAccessDenied            = "ACCESS_DENIED"
	ErrCodeReadOnly                = "READ_ONLY"
	ErrCodeInvalidPath             = "INVALID_PATH"
	ErrCodeUnauthorized            = "UNAUTHORIZED"
	ErrCodeTokenInvalid            = "TOKEN_INVALID"
	ErrCodeRefreshSuperseded       = "REFRESH_SUPERSEDED"
	ErrCodePermissionDenied        = "PERMISSION_DENIED"
	ErrCodeConflict                = "CONFLICT"
	ErrCodeValidationError         = "VALIDATION_ERROR"
	ErrCodeJobNotFound             = "JOB_NOT_FOUND"
	ErrCodeChunkMissing            = "CHUNK_MISSING"
	ErrCodeChecksumMismatch        = "CHECKSUM_MISMATCH"
	ErrCodeInternalError           = "INTERNAL_ERROR"
	ErrCodeSessionRecoveryRequired = "SESSION_RECOVERY_REQUIRED"
	ErrCodePasswordLoginDisabled   = "PASSWORD_LOGIN_DISABLED"
	ErrCodeSetupRequired           = "SETUP_REQUIRED"
	ErrCodeSetupComplete           = "SETUP_COMPLETE"
	ErrCodeSetupToken              = "SETUP_TOKEN"
	ErrCodeOwnerRequired           = "OWNER_REQUIRED"
	ErrCodeOwnerMigrationRequired  = "OWNER_MIGRATION_REQUIRED"
	ErrCodeLastOwner               = "LAST_OWNER"
	ErrCodeConfigLocked            = "CONFIG_LOCKED"
	ErrCodeInviteUnavailable       = "INVITE_UNAVAILABLE"
	ErrCodeInviteExpired           = "INVITE_EXPIRED"
	ErrCodeInviteUsed              = "INVITE_USED"
	ErrCodeTrashUnavailable        = "TRASH_UNAVAILABLE"
	ErrCodeTrashConflict           = "TRASH_CONFLICT"
	ErrCodeGrantChanged            = "GRANT_CHANGED"
)
