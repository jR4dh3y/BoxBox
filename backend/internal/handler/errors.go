package handler

import (
	"errors"
	"io/fs"
	"net/http"
	"strings"
	"unicode"

	"github.com/jR4dh3y/BoxBox/backend/internal/catalog"
	"github.com/jR4dh3y/BoxBox/backend/internal/model"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/filesystem"
	"github.com/jR4dh3y/BoxBox/backend/internal/pkg/validator"
	"github.com/jR4dh3y/BoxBox/backend/internal/service"
)

// ErrorMapping maps service errors to HTTP responses
type ErrorMapping struct {
	Error      error
	Message    string
	Code       string
	StatusCode int
}

// serviceErrorMappings contains all service error to HTTP response mappings
var serviceErrorMappings = []ErrorMapping{
	// File service errors
	{service.ErrPathNotFound, "Path not found", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrPathExists, "Path already exists", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrNotDirectory, "Path is not a directory", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrNotFile, "Path is not a file", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrPermissionDenied, "Permission denied", model.ErrCodePermissionDenied, http.StatusForbidden},
	// Before fs.ErrPermission, which the kernel's EPERM also matches.
	{service.ErrModeRefused, "Only the owner can change these permissions, and only if the item is not locked", model.ErrCodePermissionDenied, http.StatusForbidden},
	{service.ErrNotInItemGroup, "You are not in this folder's group, so changing its permissions would stop new files from inheriting the group.", model.ErrCodePermissionDenied, http.StatusForbidden},
	{service.ErrSharedGroupCleared, "This account is not in the item's group, so the change cleared its shared-group bit. The other permissions were put back; an administrator can set the bit again.", model.ErrCodePermissionDenied, http.StatusForbidden},
	{service.ErrReadOnlyFilesystem, "Mount point is read-only", model.ErrCodeReadOnly, http.StatusForbidden},
	{service.ErrLinkMode, "A link has no permissions of its own. Change the item it points to.", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrModeUnsupported, "This server cannot change permissions on its operating system", model.ErrCodeValidationError, http.StatusNotImplemented},
	{service.ErrNoFileAccess, "This account has no NAS identity. Ask an administrator to map it.", model.ErrCodePermissionDenied, http.StatusForbidden},
	// The kernel refused the account's own identity, as NAS mode intends.
	{fs.ErrPermission, "Permission denied", model.ErrCodePermissionDenied, http.StatusForbidden},
	{filesystem.ErrWorkerUnavailable, "File access is temporarily unavailable. Try again.", model.ErrCodeInternalError, http.StatusServiceUnavailable},
	{service.ErrMountPointNotFound, "Mount point not found", model.ErrCodeAccessDenied, http.StatusForbidden},
	{service.ErrInvalidOperation, "Invalid operation", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrDirectoryNotEmpty, "Directory is not empty", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrArchiveUnfinished, "This archive is still being written. Try again when its job ends.", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrCrossMountLink, "A link must point to an item on the same mount", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrLinkLeavesMount, "The link would point outside its mount from there", model.ErrCodePermissionDenied, http.StatusForbidden},
	{service.ErrLinkNamesItself, "The link would point to itself from there", model.ErrCodeValidationError, http.StatusBadRequest},
	{filesystem.ErrHiddenListUnusable, "This folder's .hidden file cannot be changed: it is not a regular file, or it is larger than 1 MB", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrUnlistableName, "A name with a line break cannot be hidden. Rename it first.", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrDirectoryTooLarge, "Directory exceeds server entry limit", model.ErrCodeValidationError, http.StatusRequestEntityTooLarge},
	{service.ErrUploadChunkRange, "startChunk is outside the upload", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrThumbnailTooLarge, "Image exceeds thumbnail limits", model.ErrCodeValidationError, http.StatusRequestEntityTooLarge},
	{service.ErrThumbnailUnsupported, "No preview available for this file", model.ErrCodeValidationError, http.StatusUnsupportedMediaType},
	{service.ErrThumbnailUnavailable, "Preview renderer unavailable", model.ErrCodeInternalError, http.StatusServiceUnavailable},

	{service.ErrChooserClosed, "File chooser request is closed", model.ErrCodeNotFound, http.StatusGone},
	{service.ErrChooserReplace, "A destination already exists. Confirm replacement.", model.ErrCodeConflict, http.StatusConflict},

	// Path validation errors
	{validator.ErrPathTraversal, "Invalid path", model.ErrCodeValidationError, http.StatusBadRequest},
	{validator.ErrEmptyPath, "Path is required", model.ErrCodeValidationError, http.StatusBadRequest},
	{validator.ErrInvalidPath, "Invalid path", model.ErrCodeValidationError, http.StatusBadRequest},
	{validator.ErrOutsideMountPoint, "Mount point not found", model.ErrCodeAccessDenied, http.StatusForbidden},
	{validator.ErrMountPointNotFound, "Mount point not found", model.ErrCodeAccessDenied, http.StatusForbidden},

	// Job service errors
	{service.ErrJobQueueFull, "Job queue is full", "RATE_LIMITED", http.StatusTooManyRequests},
	{service.ErrJobNotFound, "Job not found", model.ErrCodeJobNotFound, http.StatusNotFound},
	{service.ErrJobNotCancellable, "Job cannot be cancelled", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrInvalidJobType, "Invalid job type", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrInvalidJobParams, "Invalid job parameters", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrNoSuchQuestion, "The job is not asking this question. It may have been answered, cancelled or timed out.", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrInvalidJobAnswer, "This answer does not fit the question", model.ErrCodeValidationError, http.StatusBadRequest},

	// Recent files errors
	{service.ErrInvalidRecentFiles, "Give 1 to 200 paths", model.ErrCodeValidationError, http.StatusBadRequest},

	// Search service errors
	{service.ErrEmptyQuery, "Search query cannot be empty", model.ErrCodeValidationError, http.StatusBadRequest},

	// Catalog, gallery, smart folder and collection errors
	{service.ErrCatalogFolderNotFound, "Indexed folder not found.", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrCatalogFolderExists, "This folder is already indexed.", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrCatalogFolderOverlaps, "This folder is inside or around a folder that is already indexed.", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrSmartFolderNotFound, "Smart folder not found.", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrCollectionNotFound, "Collection not found.", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrProcessingLocked, "Processing is set in the server's configuration file or environment.", model.ErrCodeConfigLocked, http.StatusConflict},

	// Share service errors
	{service.ErrShareNotFound, "Share not found", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrShareTargetChanged, "The file changed while the link was created. Try again.", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrShareTooLarge, "Upload exceeds the size limit", model.ErrCodeValidationError, http.StatusRequestEntityTooLarge},

	// Wallpaper errors
	{service.ErrWallpaperNotFound, "Wallpaper not found", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrInvalidWallpaper, "Wallpaper must be a JPEG, PNG, GIF, or WebP image up to 20 MB with a valid display mode", model.ErrCodeValidationError, http.StatusBadRequest},

	// Desktop server and gateway errors
	{service.ErrTransferFilename, "Transfers cannot copy filenames containing percent characters", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrDesktopServerNotFound, "Saved server not found", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrDesktopServerInput, "Invalid saved server input", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrDesktopServerStorage, "Saved server storage unavailable", model.ErrCodeInternalError, http.StatusServiceUnavailable},
	{service.ErrRemoteUnavailable, "Remote server unavailable", "REMOTE_UNAVAILABLE", http.StatusBadGateway},
	{service.ErrRemoteAuthRequired, "Remote server requires pairing", "REMOTE_AUTH_REQUIRED", http.StatusBadGateway},
	{service.ErrRemotePairing, "Remote pairing code invalid or unavailable", "PAIRING_UNAVAILABLE", http.StatusBadRequest},
	{service.ErrRemoteRoute, "Remote route is not allowed", model.ErrCodeAccessDenied, http.StatusForbidden},
	{service.ErrCrossSourceMove, "Cross-source moves are unsupported; use copy", "CROSS_SOURCE_MOVE_UNSUPPORTED", http.StatusBadRequest},

	// Auth service errors
	{service.ErrPairingUnavailable, "Pairing code invalid or unavailable", "PAIRING_UNAVAILABLE", http.StatusNotFound},
	{service.ErrConnectRateLimited, "Too many pairing requests", "RATE_LIMITED", http.StatusTooManyRequests},
	{service.ErrPairingInUse, "Pairing is already enabled by another account", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrInvalidClientName, "Client name must contain 1 to 80 characters without controls", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrConnectClientNotFound, "Connected client not found", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrConnectClientLimit, "Connected client limit reached", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrConnectStorage, "Connected client storage unavailable", model.ErrCodeInternalError, http.StatusServiceUnavailable},
	{service.ErrRefreshSuperseded, "Another request refreshed this session. Retry with the current cookie.", model.ErrCodeRefreshSuperseded, http.StatusConflict},
	{service.ErrInvalidCredentials, "Invalid credentials", model.ErrCodeUnauthorized, http.StatusUnauthorized},
	{service.ErrInvalidToken, "Invalid token", model.ErrCodeTokenInvalid, http.StatusUnauthorized},
	{service.ErrTokenExpired, "Token has expired", model.ErrCodeTokenInvalid, http.StatusUnauthorized},
	{service.ErrTokenRevoked, "Token has been revoked", model.ErrCodeTokenInvalid, http.StatusUnauthorized},
	{service.ErrSessionRecoveryRequired, "Your session could not be safely recovered. Please sign in again.", model.ErrCodeSessionRecoveryRequired, http.StatusUnauthorized},
	{service.ErrPasswordLoginDisabled, "Password sign-in is disabled", model.ErrCodePasswordLoginDisabled, http.StatusForbidden},
	{service.ErrSSOAccountNotAllowed, "Account is not allowed to sign in", model.ErrCodeAccessDenied, http.StatusForbidden},
	{service.ErrSetupComplete, "Setup is already complete", model.ErrCodeSetupComplete, http.StatusConflict},
	{service.ErrSetupToken, "Setup token is incorrect", model.ErrCodeSetupToken, http.StatusForbidden},
	{service.ErrSetupUsername, "Username must be 1 to 64 bytes without spaces at the ends or control characters", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrSetupPassword, "Password must be at least 8 characters and at most 72 bytes", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrSetupConfirm, "Passwords do not match", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrSetupStorage, "Setup could not be saved", model.ErrCodeInternalError, http.StatusInternalServerError},
	{service.ErrSetupSignIn, "The account was saved but sign-in failed. Sign in with the new password.", model.ErrCodeInternalError, http.StatusInternalServerError},

	// v0.7 People, Storage, Invites, and Bounded Trash errors
	{service.ErrOwnerRequired, "Only server owners can perform this action.", model.ErrCodeOwnerRequired, http.StatusForbidden},
	{service.ErrOwnerMigrationRequired, "Confirm or configure the server owner before managing people or storage.", model.ErrCodeOwnerMigrationRequired, http.StatusConflict},
	{service.ErrLastOwner, "Cannot remove or demote the last server owner.", model.ErrCodeLastOwner, http.StatusConflict},
	{service.ErrConfigLocked, "This item is managed declaratively by YAML or environment variables.", model.ErrCodeConfigLocked, http.StatusConflict},
	{service.ErrPersonNotFound, "Person not found.", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrPersonAlreadyExists, "An account with that username already exists.", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrInviteUnavailable, "This invitation is invalid, revoked, or no longer available.", model.ErrCodeInviteUnavailable, http.StatusGone},
	{service.ErrInviteExpired, "This invitation has expired. Ask the server owner for a new invitation.", model.ErrCodeInviteExpired, http.StatusGone},
	{service.ErrInviteUsed, "This invitation has already been used.", model.ErrCodeInviteUsed, http.StatusConflict},
	{service.ErrDirectShareNotFound, "Shared access entry not found.", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrInvalidProfileArt, "Choose a valid profile photo and cover.", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrInvalidProfile, "Choose a valid avatar and a name up to 80 characters.", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrInvalidGrantInput, "Invalid folder access request.", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrMountNameConflict, "A storage root with that name already exists.", model.ErrCodeConflict, http.StatusConflict},
	{service.ErrMountNotFound, "Storage root not found.", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrInvalidMountInput, "Invalid storage root configuration.", model.ErrCodeValidationError, http.StatusBadRequest},
	{service.ErrTrashNotFound, "Trash item not found.", model.ErrCodeNotFound, http.StatusNotFound},
	{service.ErrTrashConflict, "An item already exists at the original location. Choose Keep both or Replace.", model.ErrCodeTrashConflict, http.StatusConflict},
	{service.ErrTrashUnavailable, "Trash recovery is unavailable for this item.", model.ErrCodeTrashUnavailable, http.StatusConflict},
}

// ssoErrorCodes maps a failed single sign-on to the code the login page shows; the browser
// arrives by navigation, so failures are redirects, not JSON.
var ssoErrorCodes = []struct {
	err  error
	code string
}{
	{service.ErrOIDCUnavailable, "provider_unavailable"},
	{service.ErrOIDCFlow, "flow_expired"},
	{service.ErrOIDCDenied, "denied"},
	{service.ErrOIDCProvider, "provider_error"},
	{service.ErrOIDCIdentity, "identity_invalid"},
	{service.ErrSSOAccountNotAllowed, "not_allowed"},
}

func ssoErrorCode(err error) string {
	for _, mapping := range ssoErrorCodes {
		if errors.Is(err, mapping.err) {
			return mapping.code
		}
	}
	return "server_error"
}

// HandleServiceError converts service errors to HTTP responses
// This is the centralized error handler that should be used by all handlers
func HandleServiceError(w http.ResponseWriter, err error) {
	// These carry a specific reason the person can act on.
	if errors.Is(err, service.ErrCatalogInvalid) || errors.Is(err, catalog.ErrInvalidQuery) {
		writeError(w, sentence(err), model.ErrCodeValidationError, http.StatusBadRequest)
		return
	}
	for _, mapping := range serviceErrorMappings {
		if errors.Is(err, mapping.Error) {
			writeError(w, mapping.Message, mapping.Code, mapping.StatusCode)
			return
		}
	}
	// Default to internal server error
	writeError(w, "Internal server error", model.ErrCodeInternalError, http.StatusInternalServerError)
}

func writeDesktopAppsError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, service.ErrDesktopPreferencesInput):
		writeError(w, "Invalid desktop preferences.", model.ErrCodeValidationError, http.StatusBadRequest)
	case errors.Is(err, service.ErrDesktopPreferences):
		writeError(w, "Desktop preferences could not be saved or loaded.", model.ErrCodeInternalError, http.StatusInternalServerError)
	case errors.Is(err, service.ErrDesktopRuntimeUnavailable):
		writeError(w, "Could not inspect this file type. Make sure GIO is available.", model.ErrCodeInternalError, http.StatusServiceUnavailable)
	case errors.Is(err, service.ErrDesktopApplicationUnavailable):
		writeError(w, "That application is no longer available for this file. Refresh the list and try again.", model.ErrCodeNotFound, http.StatusNotFound)
	case errors.Is(err, service.ErrDesktopTerminalUnavailable):
		writeError(w, "No supported terminal application is installed.", model.ErrCodeInternalError, http.StatusServiceUnavailable)
	case errors.Is(err, service.ErrDesktopTerminalLaunchFailed):
		writeError(w, "Could not open a terminal in that directory.", model.ErrCodeInternalError, http.StatusInternalServerError)
	case errors.Is(err, service.ErrDesktopLaunchFailed):
		writeError(w, "Could not launch the selected desktop application.", model.ErrCodeInternalError, http.StatusInternalServerError)
	case errors.Is(err, service.ErrDesktopDefaultFailed):
		writeError(w, "Could not set the default application. Check your desktop MIME association permissions and try again.", model.ErrCodeInternalError, http.StatusInternalServerError)
	default:
		HandleServiceError(w, err)
	}
}

func writeDesktopClipboardError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, service.ErrDesktopClipboardUnavailable):
		writeError(w, "Desktop clipboard helper is unavailable", model.ErrCodeInternalError, http.StatusServiceUnavailable)
	case errors.Is(err, service.ErrDesktopClipboardChanged):
		writeError(w, "Clipboard changed before the cut completed", model.ErrCodeConflict, http.StatusConflict)
	default:
		HandleServiceError(w, err)
	}
}

func writeDesktopVolumeError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, service.ErrDesktopVolumeNotFound):
		writeError(w, "This removable volume is no longer connected", model.ErrCodeNotFound, http.StatusNotFound)
	case errors.Is(err, service.ErrDesktopVolumesUnavailable):
		writeError(w, "Removable drive support is unavailable on this system", "VOLUMES_UNAVAILABLE", http.StatusServiceUnavailable)
	case errors.Is(err, service.ErrDesktopVolumeNotMounted):
		writeError(w, "Unmount the volume before ejecting it", model.ErrCodeConflict, http.StatusConflict)
	default:
		var commandErr *service.DesktopVolumeCommandError
		if errors.As(err, &commandErr) {
			writeError(w, commandErr.UserMessage(), model.ErrCodeConflict, http.StatusConflict)
			return
		}
		writeError(w, "Could not update the removable volume", model.ErrCodeInternalError, http.StatusInternalServerError)
	}
}

func writeDesktopTrashError(w http.ResponseWriter, err error) {
	switch {
	case errors.Is(err, service.ErrTrashUnavailable):
		writeError(w, "Trash is unavailable on this filesystem", "TRASH_UNAVAILABLE", http.StatusServiceUnavailable)
	case errors.Is(err, service.ErrTrashItemNotFound):
		writeError(w, "Trash item not found", model.ErrCodeNotFound, http.StatusNotFound)
	case errors.Is(err, service.ErrTrashConflict):
		writeError(w, "The original path already exists", model.ErrCodeConflict, http.StatusConflict)
	case errors.Is(err, service.ErrTrashCannotRestore):
		writeError(w, "This Trash item cannot be restored to its original location", model.ErrCodeConflict, http.StatusConflict)
	case errors.Is(err, service.ErrInvalidTrashItem):
		writeError(w, "This Trash item cannot be read safely", model.ErrCodeConflict, http.StatusConflict)
	default:
		HandleServiceError(w, err)
	}
}

// sentence turns "invalid catalog request: a name needs 1 to 120 characters"
// into "A name needs 1 to 120 characters."
func sentence(err error) string {
	message := err.Error()
	if i := strings.LastIndex(message, ": "); i >= 0 {
		message = message[i+2:]
	}
	if message == "" {
		return "Invalid request."
	}
	runes := []rune(message)
	runes[0] = unicode.ToUpper(runes[0])
	message = string(runes)
	if !strings.HasSuffix(message, ".") {
		message += "."
	}
	return message
}
