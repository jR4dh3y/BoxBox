package websocket

import (
	"context"
	"encoding/json"
	"maps"
	"sync"

	"github.com/jR4dh3y/BoxBox/backend/internal/model"
)

// Hub maintains the set of active clients and broadcasts messages to them
type Hub struct {
	// Registered clients
	clients map[*Client]bool

	// Job subscriptions - maps job ID to subscribed clients
	jobSubscriptions map[string]map[*Client]bool

	// Inbound messages from clients
	broadcast chan []byte

	// Register requests from clients
	register chan *Client

	// Unregister requests from clients
	unregister chan *Client

	// Mutex for concurrent access
	mu sync.RWMutex
}

// NewHub creates a new Hub instance
func NewHub() *Hub {
	return &Hub{
		clients:          make(map[*Client]bool),
		jobSubscriptions: make(map[string]map[*Client]bool),
		broadcast:        make(chan []byte, 256),
		register:         make(chan *Client),
		unregister:       make(chan *Client),
	}
}

// Run starts the hub's main event loop
func (h *Hub) Run(ctx context.Context) {
	for {
		select {
		case <-ctx.Done():
			h.shutdown()
			return
		case client := <-h.register:
			h.registerClient(client)
		case client := <-h.unregister:
			h.unregisterClient(client)
		case message := <-h.broadcast:
			h.broadcastMessage(message)
		}
	}
}

// registerClient adds a client to the hub
func (h *Hub) registerClient(client *Client) {
	h.mu.Lock()
	defer h.mu.Unlock()
	h.clients[client] = true
}

// unregisterClient removes a client from the hub and all subscriptions
func (h *Hub) unregisterClient(client *Client) {
	h.mu.Lock()
	defer h.mu.Unlock()

	if _, ok := h.clients[client]; ok {
		delete(h.clients, client)

		// Remove from all job subscriptions using maps.DeleteFunc
		maps.DeleteFunc(h.jobSubscriptions, func(_ string, subscribers map[*Client]bool) bool {
			delete(subscribers, client)
			return len(subscribers) == 0
		})

		close(client.send)
	}
}

// broadcastMessage sends a message to all connected clients
func (h *Hub) broadcastMessage(message []byte) {
	h.mu.RLock()
	defer h.mu.RUnlock()

	for client := range h.clients {
		select {
		case client.send <- message:
		default:
			// Client buffer full, skip this message
		}
	}
}

// shutdown closes all client connections
func (h *Hub) shutdown() {
	h.mu.Lock()
	defer h.mu.Unlock()

	for client := range h.clients {
		close(client.send)
		delete(h.clients, client)
	}
}

// Register adds a client to the hub
func (h *Hub) Register(client *Client) {
	h.register <- client
}

// Unregister removes a client from the hub
func (h *Hub) Unregister(client *Client) {
	h.unregister <- client
}

// SubscribeToJob subscribes a client to job updates
func (h *Hub) SubscribeToJob(client *Client, jobID string) {
	h.mu.Lock()
	defer h.mu.Unlock()

	if !h.clients[client] {
		return
	}
	if h.jobSubscriptions[jobID] == nil {
		h.jobSubscriptions[jobID] = make(map[*Client]bool)
	}
	h.jobSubscriptions[jobID][client] = true
}

// UnsubscribeFromJob unsubscribes a client from job updates
func (h *Hub) UnsubscribeFromJob(client *Client, jobID string) {
	h.mu.Lock()
	defer h.mu.Unlock()

	if subscribers, ok := h.jobSubscriptions[jobID]; ok {
		delete(subscribers, client)
		if len(subscribers) == 0 {
			delete(h.jobSubscriptions, jobID)
		}
	}
}

// BroadcastJobUpdate sends a job update only to clients owned by the user who
// created the job.
func (h *Hub) BroadcastJobUpdate(job *model.Job) {
	update := job.Update()

	msg := ServerMessage{
		Type:    MessageTypeJobUpdate,
		Payload: update,
	}

	data, err := json.Marshal(msg)
	if err != nil {
		return
	}

	h.mu.RLock()
	defer h.mu.RUnlock()
	for client := range h.clients {
		if client.Username() != job.Owner {
			continue
		}
		select {
		case client.send <- data:
		default:
		}
	}
}

// SendJobUpdateToSubscribers sends a job update only to subscribed clients
func (h *Hub) SendJobUpdateToSubscribers(job *model.Job) {
	h.mu.RLock()
	defer h.mu.RUnlock()

	subscribers, ok := h.jobSubscriptions[job.ID]
	if !ok || len(subscribers) == 0 {
		h.mu.RUnlock()
		h.BroadcastJobUpdate(job)
		h.mu.RLock()
		return
	}

	update := job.Update()

	msgType := MessageTypeJobUpdate
	if job.State.IsTerminal() {
		msgType = MessageTypeJobComplete
	}

	msg := ServerMessage{
		Type:    msgType,
		Payload: update,
	}

	data, err := json.Marshal(msg)
	if err != nil {
		return
	}

	for client := range subscribers {
		if client.Username() != job.Owner {
			continue
		}
		select {
		case client.send <- data:
		default:
			// Client buffer full, skip
		}
	}
}

// sendToClient delivers data only while client is still registered, preventing sends on a closed channel.
func (h *Hub) sendToClient(client *Client, data []byte) bool {
	h.mu.RLock()
	defer h.mu.RUnlock()

	if !h.clients[client] {
		return false
	}
	select {
	case client.send <- data:
		return true
	default:
		return false
	}
}

// SendError sends an error message to a specific client
func (h *Hub) SendError(client *Client, message string) {
	msg := ServerMessage{
		Type: MessageTypeError,
		Payload: map[string]string{
			"message": message,
		},
	}

	data, err := json.Marshal(msg)
	if err != nil {
		return
	}

	h.sendToClient(client, data)
}

// SendPong sends a pong response to a client
func (h *Hub) SendPong(client *Client) {
	msg := ServerMessage{
		Type:    MessageTypePong,
		Payload: nil,
	}

	data, err := json.Marshal(msg)
	if err != nil {
		return
	}

	h.sendToClient(client, data)
}

// ClientCount returns the number of connected clients
func (h *Hub) ClientCount() int {
	h.mu.RLock()
	defer h.mu.RUnlock()
	return len(h.clients)
}

// BroadcastStorageChanged notifies all connected clients that the authorized mount snapshot changed.
func (h *Hub) BroadcastStorageChanged(version uint64) {
	h.broadcastVersion(MessageTypeStorageChanged, version)
}

// BroadcastCatalogChanged tells every client that cataloged files changed.
func (h *Hub) BroadcastCatalogChanged(version uint64) {
	h.broadcastVersion(MessageTypeCatalogChanged, version)
}

// BroadcastCatalogStatus tells every client that indexing progress changed.
// Only owners' settings act on it; it carries no paths.
func (h *Hub) BroadcastCatalogStatus(version uint64) {
	h.broadcastVersion(MessageTypeCatalogStatus, version)
}

func (h *Hub) broadcastVersion(kind MessageType, version uint64) {
	msg := ServerMessage{
		Type: kind,
		Payload: map[string]any{
			"version": version,
		},
	}
	data, err := json.Marshal(msg)
	if err != nil {
		return
	}
	h.mu.RLock()
	defer h.mu.RUnlock()
	for client := range h.clients {
		select {
		case client.send <- data:
		default:
		}
	}
}

// NotifyAccessChanged tells a user's active clients that their grants or direct shares changed.
func (h *Hub) NotifyAccessChanged(username string) {
	msg := ServerMessage{
		Type: MessageTypeAccessChanged,
		Payload: map[string]string{
			"username": username,
		},
	}
	data, err := json.Marshal(msg)
	if err != nil {
		return
	}
	h.mu.RLock()
	defer h.mu.RUnlock()
	for client := range h.clients {
		if client.Username() != username {
			continue
		}
		select {
		case client.send <- data:
		default:
		}
	}
}

// DisconnectSession closes all WebSocket connections belonging to a revoked session.
func (h *Hub) DisconnectSession(sessionID string) {
	if sessionID == "" {
		return
	}
	data, _ := json.Marshal(ServerMessage{
		Type:    MessageTypeSessionRevoked,
		Payload: map[string]string{"reason": "Session revoked"},
	})
	h.mu.Lock()
	defer h.mu.Unlock()
	for client := range h.clients {
		if client.SessionID() != sessionID {
			continue
		}
		select {
		case client.send <- data:
		default:
		}
		delete(h.clients, client)
		maps.DeleteFunc(h.jobSubscriptions, func(_ string, subscribers map[*Client]bool) bool {
			delete(subscribers, client)
			return len(subscribers) == 0
		})
		close(client.send)
	}
}

// DisconnectUser closes all WebSocket connections belonging to a deleted or revoked account.
func (h *Hub) DisconnectUser(username string) {
	if username == "" {
		return
	}
	data, _ := json.Marshal(ServerMessage{
		Type:    MessageTypeSessionRevoked,
		Payload: map[string]string{"reason": "Account access revoked"},
	})
	h.mu.Lock()
	defer h.mu.Unlock()
	for client := range h.clients {
		if client.Username() != username {
			continue
		}
		select {
		case client.send <- data:
		default:
		}
		delete(h.clients, client)
		maps.DeleteFunc(h.jobSubscriptions, func(_ string, subscribers map[*Client]bool) bool {
			delete(subscribers, client)
			return len(subscribers) == 0
		})
		close(client.send)
	}
}
