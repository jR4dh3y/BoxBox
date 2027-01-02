package websocket

// MessageType represents the type of WebSocket message
type MessageType string

const (
	// Client -> Server message types
	MessageTypeSubscribe   MessageType = "subscribe"
	MessageTypeUnsubscribe MessageType = "unsubscribe"
	MessageTypePing        MessageType = "ping"

	// Server -> Client message types
	MessageTypeJobUpdate      MessageType = "job_update"
	MessageTypeJobComplete    MessageType = "job_complete"
	MessageTypeStorageChanged MessageType = "storage_changed"
	MessageTypeAccessChanged  MessageType = "access_changed"
	// MessageTypeCatalogChanged says indexed files changed: open galleries,
	// smart folders and collections fetch again. It carries no paths.
	MessageTypeCatalogChanged MessageType = "catalog_changed"
	// MessageTypeCatalogStatus says indexing or processing progress changed.
	MessageTypeCatalogStatus  MessageType = "catalog_status"
	MessageTypeSessionRevoked MessageType = "session_revoked"
	MessageTypeError          MessageType = "error"
	MessageTypePong           MessageType = "pong"
)

// ClientMessage represents a message from client to server
type ClientMessage struct {
	Type  MessageType `json:"type"`
	JobID string      `json:"jobId,omitempty"`
}

// ServerMessage represents a message from server to client
type ServerMessage struct {
	Type    MessageType `json:"type"`
	Payload interface{} `json:"payload,omitempty"`
}
