package catalog

import (
	"database/sql"
	"fmt"
)

// The durable schema. Each entry upgrades the previous version; never edit one
// that has shipped.
var durableMigrations = []string{
	`CREATE TABLE indexed_folders (
		id INTEGER PRIMARY KEY,
		path TEXT NOT NULL UNIQUE,
		added_by TEXT NOT NULL,
		added_at INTEGER NOT NULL,
		read_contents INTEGER NOT NULL DEFAULT 1
	);
	CREATE TABLE exclusions (
		id INTEGER PRIMARY KEY,
		kind TEXT NOT NULL CHECK (kind IN ('path', 'name')),
		value TEXT NOT NULL,
		UNIQUE (kind, value)
	);
	CREATE TABLE folder_consent (
		folder_id INTEGER NOT NULL REFERENCES indexed_folders(id) ON DELETE CASCADE,
		processor TEXT NOT NULL,
		kind TEXT NOT NULL,
		granted_by TEXT NOT NULL,
		granted_at INTEGER NOT NULL,
		PRIMARY KEY (folder_id, processor, kind)
	);
	CREATE TABLE processing (
		id INTEGER PRIMARY KEY CHECK (id = 1),
		provider TEXT NOT NULL DEFAULT 'off',
		endpoint TEXT NOT NULL DEFAULT '',
		embed_model TEXT NOT NULL DEFAULT '',
		read_model TEXT NOT NULL DEFAULT '',
		paused INTEGER NOT NULL DEFAULT 0,
		monthly_requests INTEGER NOT NULL DEFAULT 0,
		monthly_tokens INTEGER NOT NULL DEFAULT 0,
		updated_by TEXT NOT NULL DEFAULT '',
		updated_at INTEGER NOT NULL DEFAULT 0
	);
	INSERT INTO processing (id) VALUES (1);
	CREATE TABLE usage (
		month TEXT NOT NULL,
		processor TEXT NOT NULL,
		requests INTEGER NOT NULL DEFAULT 0,
		tokens INTEGER NOT NULL DEFAULT 0,
		bytes_sent INTEGER NOT NULL DEFAULT 0,
		PRIMARY KEY (month, processor)
	);
	CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
	CREATE TABLE smart_folders (
		id TEXT PRIMARY KEY,
		owner TEXT NOT NULL,
		name TEXT NOT NULL,
		query TEXT NOT NULL,
		created_at INTEGER NOT NULL,
		updated_at INTEGER NOT NULL
	);
	CREATE INDEX smart_folders_owner ON smart_folders (owner);
	CREATE TABLE collections (
		id TEXT PRIMARY KEY,
		owner TEXT NOT NULL,
		name TEXT NOT NULL,
		created_at INTEGER NOT NULL,
		updated_at INTEGER NOT NULL
	);
	CREATE INDEX collections_owner ON collections (owner);
	CREATE TABLE collection_items (
		collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
		path TEXT NOT NULL,
		added_at INTEGER NOT NULL,
		PRIMARY KEY (collection_id, path)
	);
	CREATE INDEX collection_items_path ON collection_items (path);`,
}

// catalogDDL creates the rebuildable tables. folder_id refers to
// main.indexed_folders; SQLite cannot enforce a key across files, so removing
// a folder deletes its rows explicitly.
const catalogDDL = `
CREATE TABLE IF NOT EXISTS catalog.meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS catalog.files (
	id INTEGER PRIMARY KEY,
	folder_id INTEGER NOT NULL,
	rel TEXT NOT NULL,
	parent TEXT NOT NULL,
	name TEXT NOT NULL,
	is_dir INTEGER NOT NULL,
	size INTEGER NOT NULL,
	mtime INTEGER NOT NULL,
	device INTEGER NOT NULL DEFAULT 0,
	inode INTEGER NOT NULL DEFAULT 0,
	kind TEXT NOT NULL,
	mime TEXT NOT NULL DEFAULT '',
	hidden INTEGER NOT NULL DEFAULT 0,
	inside_hidden INTEGER NOT NULL DEFAULT 0,
	taken INTEGER,
	when_ms INTEGER NOT NULL,
	month INTEGER NOT NULL DEFAULT 0,
	width INTEGER NOT NULL DEFAULT 0,
	height INTEGER NOT NULL DEFAULT 0,
	duration_ms INTEGER NOT NULL DEFAULT 0,
	camera TEXT NOT NULL DEFAULT '',
	details INTEGER NOT NULL DEFAULT 0,
	details_mtime INTEGER NOT NULL DEFAULT 0,
	details_size INTEGER NOT NULL DEFAULT -1,
	UNIQUE (folder_id, rel)
);
CREATE INDEX IF NOT EXISTS catalog.files_parent ON files (folder_id, parent);
CREATE INDEX IF NOT EXISTS catalog.files_when ON files (kind, when_ms);
CREATE INDEX IF NOT EXISTS catalog.files_month ON files (kind, month, folder_id, is_dir, hidden, inside_hidden);
CREATE INDEX IF NOT EXISTS catalog.files_identity ON files (device, inode);
CREATE INDEX IF NOT EXISTS catalog.files_details ON files (details);
CREATE VIRTUAL TABLE IF NOT EXISTS catalog.names USING fts5(
	name, content='files', content_rowid='id', tokenize='trigram remove_diacritics 1'
);
CREATE TRIGGER IF NOT EXISTS catalog.files_names_insert AFTER INSERT ON files BEGIN
	INSERT INTO names (rowid, name) VALUES (new.id, new.name);
END;
CREATE TRIGGER IF NOT EXISTS catalog.files_names_delete AFTER DELETE ON files BEGIN
	INSERT INTO names (names, rowid, name) VALUES ('delete', old.id, old.name);
END;
CREATE TRIGGER IF NOT EXISTS catalog.files_names_update AFTER UPDATE OF name ON files BEGIN
	INSERT INTO names (names, rowid, name) VALUES ('delete', old.id, old.name);
	INSERT INTO names (rowid, name) VALUES (new.id, new.name);
END;
CREATE TABLE IF NOT EXISTS catalog.parts (
	id INTEGER PRIMARY KEY,
	file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
	source TEXT NOT NULL,
	page INTEGER NOT NULL DEFAULT 0,
	at_ms INTEGER NOT NULL DEFAULT -1,
	body TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS catalog.parts_file ON parts (file_id);
CREATE VIRTUAL TABLE IF NOT EXISTS catalog.parts_text USING fts5(
	body, content='parts', content_rowid='id', tokenize='unicode61 remove_diacritics 2'
);
CREATE TRIGGER IF NOT EXISTS catalog.parts_text_insert AFTER INSERT ON parts BEGIN
	INSERT INTO parts_text (rowid, body) VALUES (new.id, new.body);
END;
CREATE TRIGGER IF NOT EXISTS catalog.parts_text_delete AFTER DELETE ON parts BEGIN
	INSERT INTO parts_text (parts_text, rowid, body) VALUES ('delete', old.id, old.body);
END;
CREATE TABLE IF NOT EXISTS catalog.vectors (
	id INTEGER PRIMARY KEY,
	file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
	model TEXT NOT NULL,
	source TEXT NOT NULL,
	page INTEGER NOT NULL DEFAULT 0,
	at_ms INTEGER NOT NULL DEFAULT -1,
	vec BLOB NOT NULL
);
CREATE INDEX IF NOT EXISTS catalog.vectors_file ON vectors (file_id);
CREATE INDEX IF NOT EXISTS catalog.vectors_model ON vectors (model);
CREATE TABLE IF NOT EXISTS catalog.tasks (
	file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
	task TEXT NOT NULL,
	state INTEGER NOT NULL DEFAULT 0,
	attempts INTEGER NOT NULL DEFAULT 0,
	error TEXT NOT NULL DEFAULT '',
	done_for TEXT NOT NULL DEFAULT '',
	PRIMARY KEY (file_id, task)
);
CREATE INDEX IF NOT EXISTS catalog.tasks_state ON tasks (state, task);
CREATE TABLE IF NOT EXISTS catalog.folder_state (
	folder_id INTEGER PRIMARY KEY,
	scanned_at INTEGER NOT NULL DEFAULT 0,
	complete INTEGER NOT NULL DEFAULT 0
);
`

func migrateDurable(db *sql.DB) error {
	if _, err := db.Exec(`CREATE TABLE IF NOT EXISTS main.meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)`); err != nil {
		return fmt.Errorf("catalog settings: %w", err)
	}
	var version int
	err := db.QueryRow(`SELECT CAST(value AS INTEGER) FROM main.meta WHERE key = 'schema'`).Scan(&version)
	if err != nil && err != sql.ErrNoRows {
		return fmt.Errorf("catalog settings version: %w", err)
	}
	if version > durableSchema {
		return fmt.Errorf("catalog settings come from a newer BoxBox (version %d)", version)
	}
	for ; version < len(durableMigrations); version++ {
		tx, err := db.Begin()
		if err != nil {
			return err
		}
		if _, err := tx.Exec(durableMigrations[version]); err != nil {
			_ = tx.Rollback()
			return fmt.Errorf("upgrade catalog settings to %d: %w", version+1, err)
		}
		if _, err := tx.Exec(`INSERT INTO main.meta (key, value) VALUES ('schema', ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value`, version+1); err != nil {
			_ = tx.Rollback()
			return err
		}
		if err := tx.Commit(); err != nil {
			return err
		}
	}
	return nil
}

func catalogIsStale(db *sql.DB) (bool, error) {
	var exists int
	if err := db.QueryRow(`SELECT count(*) FROM catalog.sqlite_master WHERE name = 'meta'`).Scan(&exists); err != nil {
		return false, fmt.Errorf("read catalog: %w", err)
	}
	if exists == 0 {
		return false, nil
	}
	var version int
	err := db.QueryRow(`SELECT CAST(value AS INTEGER) FROM catalog.meta WHERE key = 'schema'`).Scan(&version)
	if err == sql.ErrNoRows {
		return true, nil
	}
	if err != nil {
		return false, fmt.Errorf("read catalog version: %w", err)
	}
	return version != catalogSchema, nil
}

func createCatalog(db *sql.DB) error {
	// Takes effect only on a new file. Deleting generated data can then give
	// pages back with incremental_vacuum instead of a full VACUUM.
	if _, err := db.Exec(`PRAGMA catalog.auto_vacuum = INCREMENTAL`); err != nil {
		return fmt.Errorf("create catalog: %w", err)
	}
	if _, err := db.Exec(catalogDDL); err != nil {
		return fmt.Errorf("create catalog: %w", err)
	}
	_, err := db.Exec(`INSERT INTO catalog.meta (key, value) VALUES ('schema', ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value`, catalogSchema)
	return err
}
