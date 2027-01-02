package catalog

import (
	"context"
	"crypto/rand"
	"database/sql"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"strings"
	"time"
)

// Folder is a folder the owner chose to index, by virtual path.
type Folder struct {
	ID           int64
	Path         string
	AddedBy      string
	AddedAt      time.Time
	ReadContents bool
}

// ExclusionKind says what an exclusion matches.
type ExclusionKind string

const (
	// ExcludePath skips a virtual folder and everything below it.
	ExcludePath ExclusionKind = "path"
	// ExcludeName skips any entry whose name matches a pattern, such as node_modules.
	ExcludeName ExclusionKind = "name"
)

type Exclusion struct {
	ID    int64
	Kind  ExclusionKind
	Value string
}

// DataKind is a kind of data a folder may send to a processor.
type DataKind string

const (
	SendText   DataKind = "text"
	SendPhotos DataKind = "photos"
	SendScans  DataKind = "scans"
	SendAudio  DataKind = "audio"
	SendVideo  DataKind = "video"
)

var DataKinds = []DataKind{SendText, SendPhotos, SendScans, SendAudio, SendVideo}

func (k DataKind) Valid() bool {
	for _, kind := range DataKinds {
		if k == kind {
			return true
		}
	}
	return false
}

func millis(t time.Time) int64      { return t.UnixMilli() }
func fromMillis(ms int64) time.Time { return time.UnixMilli(ms) }

func (s *Store) Folders(ctx context.Context) ([]Folder, error) {
	var folders []Folder
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT id, path, added_by, added_at, read_contents FROM main.indexed_folders ORDER BY path`)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var f Folder
			var added int64
			if err := rows.Scan(&f.ID, &f.Path, &f.AddedBy, &added, &f.ReadContents); err != nil {
				return err
			}
			f.AddedAt = fromMillis(added)
			folders = append(folders, f)
		}
		return rows.Err()
	})
	return folders, err
}

func (s *Store) AddFolder(ctx context.Context, path, by string, readContents bool) (Folder, error) {
	f := Folder{Path: path, AddedBy: by, AddedAt: time.Now(), ReadContents: readContents}
	err := s.write(ctx, func(tx *sql.Tx) error {
		result, err := tx.ExecContext(ctx, `INSERT INTO main.indexed_folders (path, added_by, added_at, read_contents) VALUES (?, ?, ?, ?)`, path, by, millis(f.AddedAt), readContents)
		if isUniqueViolation(err) {
			return ErrExists
		}
		if err != nil {
			return err
		}
		f.ID, err = result.LastInsertId()
		return err
	})
	return f, err
}

func (s *Store) SetReadContents(ctx context.Context, id int64, read bool) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		return expectRow(tx.ExecContext(ctx, `UPDATE main.indexed_folders SET read_contents = ? WHERE id = ?`, read, id))
	})
}

// RemoveFolder forgets the folder, its consent and everything indexed in it.
func (s *Store) RemoveFolder(ctx context.Context, id int64) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		if err := expectRow(tx.ExecContext(ctx, `DELETE FROM main.indexed_folders WHERE id = ?`, id)); err != nil {
			return err
		}
		if _, err := tx.ExecContext(ctx, `DELETE FROM catalog.files WHERE folder_id = ?`, id); err != nil {
			return err
		}
		_, err := tx.ExecContext(ctx, `DELETE FROM catalog.folder_state WHERE folder_id = ?`, id)
		return err
	})
}

func (s *Store) Exclusions(ctx context.Context) ([]Exclusion, error) {
	var list []Exclusion
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT id, kind, value FROM main.exclusions ORDER BY kind, value`)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var e Exclusion
			if err := rows.Scan(&e.ID, &e.Kind, &e.Value); err != nil {
				return err
			}
			list = append(list, e)
		}
		return rows.Err()
	})
	return list, err
}

func (s *Store) AddExclusion(ctx context.Context, kind ExclusionKind, value string) (Exclusion, error) {
	e := Exclusion{Kind: kind, Value: value}
	err := s.write(ctx, func(tx *sql.Tx) error {
		result, err := tx.ExecContext(ctx, `INSERT INTO main.exclusions (kind, value) VALUES (?, ?)`, kind, value)
		if isUniqueViolation(err) {
			return ErrExists
		}
		if err != nil {
			return err
		}
		e.ID, err = result.LastInsertId()
		return err
	})
	return e, err
}

func (s *Store) RemoveExclusion(ctx context.Context, id int64) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		return expectRow(tx.ExecContext(ctx, `DELETE FROM main.exclusions WHERE id = ?`, id))
	})
}

// Consent lists the kinds each folder may send to processor, by folder ID.
func (s *Store) Consent(ctx context.Context, processor string) (map[int64][]DataKind, error) {
	consent := map[int64][]DataKind{}
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT folder_id, kind FROM main.folder_consent WHERE processor = ? ORDER BY folder_id, kind`, processor)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var id int64
			var kind DataKind
			if err := rows.Scan(&id, &kind); err != nil {
				return err
			}
			consent[id] = append(consent[id], kind)
		}
		return rows.Err()
	})
	return consent, err
}

// SetConsent replaces what folder may send to processor.
func (s *Store) SetConsent(ctx context.Context, folder int64, processor string, kinds []DataKind, by string) error {
	now := millis(time.Now())
	return s.write(ctx, func(tx *sql.Tx) error {
		if _, err := tx.ExecContext(ctx, `DELETE FROM main.folder_consent WHERE folder_id = ? AND processor = ?`, folder, processor); err != nil {
			return err
		}
		for _, kind := range kinds {
			if _, err := tx.ExecContext(ctx, `INSERT INTO main.folder_consent (folder_id, processor, kind, granted_by, granted_at) VALUES (?, ?, ?, ?, ?)`, folder, processor, kind, by, now); err != nil {
				return err
			}
		}
		return nil
	})
}

// Provider names who processes data.
type Provider string

const (
	ProviderOff    Provider = "off"
	ProviderOllama Provider = "ollama"
	ProviderOpenAI Provider = "openai"
	ProviderGemini Provider = "gemini"
)

func (p Provider) Valid() bool {
	switch p {
	case ProviderOff, ProviderOllama, ProviderOpenAI, ProviderGemini:
		return true
	}
	return false
}

// Processing is the processor the owner chose in the GUI. Configuration files
// and the environment override it; see the service.
type Processing struct {
	Provider        Provider
	Endpoint        string
	EmbedModel      string
	ReadModel       string
	Paused          bool
	MonthlyRequests int64
	MonthlyTokens   int64
	UpdatedBy       string
	UpdatedAt       time.Time
}

func (s *Store) Processing(ctx context.Context) (Processing, error) {
	var p Processing
	err := s.read(func(db *sql.DB) error {
		var updated int64
		err := db.QueryRowContext(ctx, `SELECT provider, endpoint, embed_model, read_model, paused, monthly_requests, monthly_tokens, updated_by, updated_at FROM main.processing WHERE id = 1`).
			Scan(&p.Provider, &p.Endpoint, &p.EmbedModel, &p.ReadModel, &p.Paused, &p.MonthlyRequests, &p.MonthlyTokens, &p.UpdatedBy, &updated)
		p.UpdatedAt = fromMillis(updated)
		return err
	})
	return p, err
}

func (s *Store) SetProcessing(ctx context.Context, p Processing) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		_, err := tx.ExecContext(ctx, `UPDATE main.processing SET provider = ?, endpoint = ?, embed_model = ?, read_model = ?, paused = ?, monthly_requests = ?, monthly_tokens = ?, updated_by = ?, updated_at = ? WHERE id = 1`,
			p.Provider, p.Endpoint, p.EmbedModel, p.ReadModel, p.Paused, p.MonthlyRequests, p.MonthlyTokens, p.UpdatedBy, millis(time.Now()))
		return err
	})
}

// Usage is what one processor was sent in one month.
type Usage struct {
	Month     string
	Requests  int64
	Tokens    int64
	BytesSent int64
}

func Month(t time.Time) string { return t.UTC().Format("2006-01") }

func (s *Store) Usage(ctx context.Context, month, processor string) (Usage, error) {
	u := Usage{Month: month}
	err := s.read(func(db *sql.DB) error {
		err := db.QueryRowContext(ctx, `SELECT requests, tokens, bytes_sent FROM main.usage WHERE month = ? AND processor = ?`, month, processor).Scan(&u.Requests, &u.Tokens, &u.BytesSent)
		if errors.Is(err, sql.ErrNoRows) {
			return nil
		}
		return err
	})
	return u, err
}

func (s *Store) AddUsage(ctx context.Context, month, processor string, requests, tokens, bytes int64) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		_, err := tx.ExecContext(ctx, `INSERT INTO main.usage (month, processor, requests, tokens, bytes_sent) VALUES (?, ?, ?, ?, ?)
			ON CONFLICT (month, processor) DO UPDATE SET requests = requests + excluded.requests, tokens = tokens + excluded.tokens, bytes_sent = bytes_sent + excluded.bytes_sent`,
			month, processor, requests, tokens, bytes)
		return err
	})
}

// Setting reads a durable setting, or fallback when unset.
func (s *Store) Setting(ctx context.Context, key, fallback string) (string, error) {
	value := fallback
	err := s.read(func(db *sql.DB) error {
		err := db.QueryRowContext(ctx, `SELECT value FROM main.settings WHERE key = ?`, key).Scan(&value)
		if errors.Is(err, sql.ErrNoRows) {
			return nil
		}
		return err
	})
	return value, err
}

func (s *Store) SetSetting(ctx context.Context, key, value string) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		_, err := tx.ExecContext(ctx, `INSERT INTO main.settings (key, value) VALUES (?, ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value`, key, value)
		return err
	})
}

// SmartFolder is a saved query that one person owns.
type SmartFolder struct {
	ID        string
	Owner     string
	Name      string
	Query     Query
	CreatedAt time.Time
	UpdatedAt time.Time
}

func newID() string {
	var b [12]byte
	_, _ = rand.Read(b[:])
	return hex.EncodeToString(b[:])
}

func (s *Store) SmartFolders(ctx context.Context, owner string) ([]SmartFolder, error) {
	var list []SmartFolder
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT id, owner, name, query, created_at, updated_at FROM main.smart_folders WHERE owner = ? ORDER BY name COLLATE NOCASE`, owner)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			folder, err := scanSmartFolder(rows)
			if err != nil {
				return err
			}
			list = append(list, folder)
		}
		return rows.Err()
	})
	return list, err
}

type scanner interface{ Scan(...any) error }

func scanSmartFolder(row scanner) (SmartFolder, error) {
	var f SmartFolder
	var query string
	var created, updated int64
	if err := row.Scan(&f.ID, &f.Owner, &f.Name, &query, &created, &updated); err != nil {
		return f, err
	}
	if err := json.Unmarshal([]byte(query), &f.Query); err != nil {
		return f, fmt.Errorf("smart folder %s: %w", f.ID, err)
	}
	f.CreatedAt, f.UpdatedAt = fromMillis(created), fromMillis(updated)
	return f, nil
}

func (s *Store) SmartFolder(ctx context.Context, owner, id string) (SmartFolder, error) {
	var folder SmartFolder
	err := s.read(func(db *sql.DB) error {
		var err error
		folder, err = scanSmartFolder(db.QueryRowContext(ctx, `SELECT id, owner, name, query, created_at, updated_at FROM main.smart_folders WHERE owner = ? AND id = ?`, owner, id))
		if errors.Is(err, sql.ErrNoRows) {
			return ErrNotFound
		}
		return err
	})
	return folder, err
}

func (s *Store) CreateSmartFolder(ctx context.Context, owner, name string, query Query) (SmartFolder, error) {
	now := time.Now()
	folder := SmartFolder{ID: newID(), Owner: owner, Name: name, Query: query, CreatedAt: now, UpdatedAt: now}
	encoded, err := json.Marshal(query)
	if err != nil {
		return folder, err
	}
	err = s.write(ctx, func(tx *sql.Tx) error {
		_, err := tx.ExecContext(ctx, `INSERT INTO main.smart_folders (id, owner, name, query, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?)`,
			folder.ID, owner, name, string(encoded), millis(now), millis(now))
		return err
	})
	return folder, err
}

// UpdateSmartFolder changes the name, the query, or both. A nil leaves it.
func (s *Store) UpdateSmartFolder(ctx context.Context, owner, id string, name *string, query *Query) (SmartFolder, error) {
	var folder SmartFolder
	err := s.write(ctx, func(tx *sql.Tx) error {
		var err error
		folder, err = scanSmartFolder(tx.QueryRowContext(ctx, `SELECT id, owner, name, query, created_at, updated_at FROM main.smart_folders WHERE owner = ? AND id = ?`, owner, id))
		if errors.Is(err, sql.ErrNoRows) {
			return ErrNotFound
		}
		if err != nil {
			return err
		}
		if name != nil {
			folder.Name = *name
		}
		if query != nil {
			folder.Query = *query
		}
		folder.UpdatedAt = time.Now()
		encoded, err := json.Marshal(folder.Query)
		if err != nil {
			return err
		}
		_, err = tx.ExecContext(ctx, `UPDATE main.smart_folders SET name = ?, query = ?, updated_at = ? WHERE id = ?`, folder.Name, string(encoded), millis(folder.UpdatedAt), id)
		return err
	})
	return folder, err
}

func (s *Store) DeleteSmartFolder(ctx context.Context, owner, id string) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		return expectRow(tx.ExecContext(ctx, `DELETE FROM main.smart_folders WHERE owner = ? AND id = ?`, owner, id))
	})
}

// Collection is a named set of files one person picked.
type Collection struct {
	ID        string
	Owner     string
	Name      string
	Count     int
	CreatedAt time.Time
	UpdatedAt time.Time
}

const collectionColumns = `c.id, c.owner, c.name, (SELECT count(*) FROM main.collection_items i WHERE i.collection_id = c.id), c.created_at, c.updated_at`

func scanCollection(row scanner) (Collection, error) {
	var c Collection
	var created, updated int64
	if err := row.Scan(&c.ID, &c.Owner, &c.Name, &c.Count, &created, &updated); err != nil {
		return c, err
	}
	c.CreatedAt, c.UpdatedAt = fromMillis(created), fromMillis(updated)
	return c, nil
}

func (s *Store) Collections(ctx context.Context, owner string) ([]Collection, error) {
	var list []Collection
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT `+collectionColumns+` FROM main.collections c WHERE c.owner = ? ORDER BY c.name COLLATE NOCASE`, owner)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			c, err := scanCollection(rows)
			if err != nil {
				return err
			}
			list = append(list, c)
		}
		return rows.Err()
	})
	return list, err
}

func (s *Store) Collection(ctx context.Context, owner, id string) (Collection, error) {
	var c Collection
	err := s.read(func(db *sql.DB) error {
		var err error
		c, err = scanCollection(db.QueryRowContext(ctx, `SELECT `+collectionColumns+` FROM main.collections c WHERE c.owner = ? AND c.id = ?`, owner, id))
		if errors.Is(err, sql.ErrNoRows) {
			return ErrNotFound
		}
		return err
	})
	return c, err
}

func (s *Store) CreateCollection(ctx context.Context, owner, name string, paths []string) (Collection, error) {
	now := time.Now()
	c := Collection{ID: newID(), Owner: owner, Name: name, CreatedAt: now, UpdatedAt: now}
	err := s.write(ctx, func(tx *sql.Tx) error {
		if _, err := tx.ExecContext(ctx, `INSERT INTO main.collections (id, owner, name, created_at, updated_at) VALUES (?, ?, ?, ?, ?)`, c.ID, owner, name, millis(now), millis(now)); err != nil {
			return err
		}
		added, err := addItems(ctx, tx, c.ID, paths, now)
		c.Count = added
		return err
	})
	return c, err
}

func addItems(ctx context.Context, tx *sql.Tx, id string, paths []string, now time.Time) (int, error) {
	added := 0
	for _, path := range paths {
		result, err := tx.ExecContext(ctx, `INSERT INTO main.collection_items (collection_id, path, added_at) VALUES (?, ?, ?) ON CONFLICT DO NOTHING`, id, path, millis(now))
		if err != nil {
			return added, err
		}
		if n, _ := result.RowsAffected(); n > 0 {
			added++
		}
	}
	return added, nil
}

func (s *Store) RenameCollection(ctx context.Context, owner, id, name string) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		return expectRow(tx.ExecContext(ctx, `UPDATE main.collections SET name = ?, updated_at = ? WHERE owner = ? AND id = ?`, name, millis(time.Now()), owner, id))
	})
}

func (s *Store) DeleteCollection(ctx context.Context, owner, id string) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		return expectRow(tx.ExecContext(ctx, `DELETE FROM main.collections WHERE owner = ? AND id = ?`, owner, id))
	})
}

// AddToCollection adds paths and reports how many were new.
func (s *Store) AddToCollection(ctx context.Context, owner, id string, paths []string) (int, error) {
	added := 0
	err := s.write(ctx, func(tx *sql.Tx) error {
		if err := ownsCollection(ctx, tx, owner, id); err != nil {
			return err
		}
		var err error
		added, err = addItems(ctx, tx, id, paths, time.Now())
		if err != nil {
			return err
		}
		_, err = tx.ExecContext(ctx, `UPDATE main.collections SET updated_at = ? WHERE id = ?`, millis(time.Now()), id)
		return err
	})
	return added, err
}

func (s *Store) RemoveFromCollection(ctx context.Context, owner, id string, paths []string) (int, error) {
	removed := 0
	err := s.write(ctx, func(tx *sql.Tx) error {
		if err := ownsCollection(ctx, tx, owner, id); err != nil {
			return err
		}
		for _, path := range paths {
			result, err := tx.ExecContext(ctx, `DELETE FROM main.collection_items WHERE collection_id = ? AND path = ?`, id, path)
			if err != nil {
				return err
			}
			if n, _ := result.RowsAffected(); n > 0 {
				removed++
			}
		}
		_, err := tx.ExecContext(ctx, `UPDATE main.collections SET updated_at = ? WHERE id = ?`, millis(time.Now()), id)
		return err
	})
	return removed, err
}

func ownsCollection(ctx context.Context, tx *sql.Tx, owner, id string) error {
	var found int
	err := tx.QueryRowContext(ctx, `SELECT 1 FROM main.collections WHERE owner = ? AND id = ?`, owner, id).Scan(&found)
	if errors.Is(err, sql.ErrNoRows) {
		return ErrNotFound
	}
	return err
}

// CollectionPaths lists a collection's paths, newest first.
func (s *Store) CollectionPaths(ctx context.Context, owner, id string) ([]string, error) {
	var paths []string
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT i.path FROM main.collection_items i JOIN main.collections c ON c.id = i.collection_id WHERE c.owner = ? AND c.id = ? ORDER BY i.added_at DESC, i.path`, owner, id)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var path string
			if err := rows.Scan(&path); err != nil {
				return err
			}
			paths = append(paths, path)
		}
		return rows.Err()
	})
	if err == nil && paths == nil {
		if _, err := s.Collection(ctx, owner, id); err != nil {
			return nil, err
		}
	}
	return paths, err
}

// PathMove is one virtual path rename or move to apply to saved collections.
type PathMove struct {
	From string
	To   string
}

// MovePaths updates collection items after a rename or move from one virtual
// path to another, for the item itself and anything below it.
func (s *Store) MovePaths(ctx context.Context, from, to string) error {
	return s.MovePathsBatch(ctx, []PathMove{{From: from, To: to}})
}

// MovePathsBatch applies a set of virtual path moves simultaneously against the
// original collection paths, so swaps and shifted names follow each file once.
func (s *Store) MovePathsBatch(ctx context.Context, moves []PathMove) error {
	cleaned := make([]PathMove, 0, len(moves))
	for _, m := range moves {
		if m.From != "" && m.To != "" && m.From != m.To {
			cleaned = append(cleaned, m)
		}
	}
	if len(cleaned) == 0 {
		return nil
	}
	return s.write(ctx, func(tx *sql.Tx) error {
		type itemRow struct {
			collectionID string
			path         string
			addedAt      int64
		}
		seen := map[struct{ c, p string }]bool{}
		var matched []itemRow
		for _, m := range cleaned {
			prefix := m.From + "/"
			rows, err := tx.QueryContext(ctx, `SELECT collection_id, path, added_at FROM main.collection_items WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2`, m.From, prefix)
			if err != nil {
				return err
			}
			for rows.Next() {
				var r itemRow
				if err := rows.Scan(&r.collectionID, &r.path, &r.addedAt); err != nil {
					_ = rows.Close()
					return err
				}
				key := struct{ c, p string }{r.collectionID, r.path}
				if !seen[key] {
					seen[key] = true
					matched = append(matched, r)
				}
			}
			if err := rows.Close(); err != nil {
				return err
			}
			if err := rows.Err(); err != nil {
				return err
			}
		}
		if len(matched) == 0 {
			return nil
		}
		remap := func(oldPath string) (string, bool) {
			bestLen := -1
			var out string
			for _, m := range cleaned {
				if oldPath == m.From {
					return m.To, true
				}
				if strings.HasPrefix(oldPath, m.From+"/") && len(m.From) > bestLen {
					bestLen = len(m.From)
					out = m.To + oldPath[len(m.From):]
				}
			}
			return out, bestLen >= 0
		}
		type updatedRow struct {
			collectionID string
			oldPath      string
			newPath      string
			addedAt      int64
		}
		updates := make([]updatedRow, 0, len(matched))
		for _, r := range matched {
			if next, ok := remap(r.path); ok && next != r.path {
				updates = append(updates, updatedRow{collectionID: r.collectionID, oldPath: r.path, newPath: next, addedAt: r.addedAt})
			}
		}
		for _, u := range updates {
			if _, err := tx.ExecContext(ctx, `DELETE FROM main.collection_items WHERE collection_id = ? AND path = ?`, u.collectionID, u.oldPath); err != nil {
				return err
			}
		}
		for _, u := range updates {
			if _, err := tx.ExecContext(ctx, `INSERT OR IGNORE INTO main.collection_items (collection_id, path, added_at) VALUES (?, ?, ?)`, u.collectionID, u.newPath, u.addedAt); err != nil {
				return err
			}
		}
		return nil
	})
}

func expectRow(result sql.Result, err error) error {
	if err != nil {
		return err
	}
	if n, err := result.RowsAffected(); err == nil && n == 0 {
		return ErrNotFound
	}
	return nil
}
