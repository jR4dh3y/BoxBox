// Package catalog stores what BoxBox knows about indexed folders in SQLite.
//
// Two files open as one database. boxbox.db holds what people chose: indexed
// folders, exclusions, consent, smart folders, collections, processing
// settings and usage. catalog.db holds what BoxBox can rebuild from the files:
// entries, extracted text, vectors and the work queue. Rebuilding deletes
// catalog.db and never touches boxbox.db.
package catalog

import (
	"context"
	"database/sql"
	"database/sql/driver"
	"errors"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"sync"

	"modernc.org/sqlite"
)

const (
	durableFile = "boxbox.db"
	catalogFile = "catalog.db"
	// catalogSchema changes whenever the rebuildable tables change. A catalog
	// written by another version is deleted and rebuilt, never migrated.
	catalogSchema = 1
	durableSchema = 1
)

// Store is the open pair of databases. Its methods are safe for concurrent use.
type Store struct {
	dir string

	// mu guards db: Rebuild swaps it while no query runs.
	mu sync.RWMutex
	db *sql.DB
}

// Open opens or creates both files in dir.
func Open(dir string) (*Store, error) {
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return nil, fmt.Errorf("catalog directory: %w", err)
	}
	s := &Store{dir: dir}
	if err := s.open(); err != nil {
		return nil, err
	}
	return s, nil
}

func (s *Store) open() error {
	db, err := openPair(s.dir)
	if err != nil {
		return err
	}
	if err := migrateDurable(db); err != nil {
		_ = db.Close()
		return err
	}
	stale, err := catalogIsStale(db)
	if err != nil {
		_ = db.Close()
		return err
	}
	if stale {
		_ = db.Close()
		if err := removeCatalogFiles(s.dir); err != nil {
			return err
		}
		if db, err = openPair(s.dir); err != nil {
			return err
		}
	}
	if err := createCatalog(db); err != nil {
		_ = db.Close()
		return err
	}
	s.db = db
	return nil
}

func openPair(dir string) (*sql.DB, error) {
	// _txlock=immediate takes the write lock at BEGIN, so two writers queue on
	// busy_timeout instead of failing to upgrade a read lock.
	query := url.Values{}
	for _, pragma := range []string{"journal_mode(WAL)", "foreign_keys(1)", "busy_timeout(15000)", "synchronous(NORMAL)"} {
		query.Add("_pragma", pragma)
	}
	query.Set("_txlock", "immediate")
	dsn := "file:" + filepath.Join(dir, durableFile) + "?" + query.Encode()
	base, err := sqlite.NewConnector(dsn)
	if err != nil {
		return nil, err
	}
	db := sql.OpenDB(attachingConnector{base: base, catalog: filepath.Join(dir, catalogFile)})
	// Every pooled connection attaches catalog.db itself; a ping proves both open.
	if err := db.Ping(); err != nil {
		_ = db.Close()
		return nil, fmt.Errorf("open catalog: %w", err)
	}
	return db, nil
}

// attachingConnector attaches catalog.db to each new connection, so every
// query can join both files.
type attachingConnector struct {
	base    driver.Connector
	catalog string
}

func (c attachingConnector) Connect(ctx context.Context) (driver.Conn, error) {
	conn, err := c.base.Connect(ctx)
	if err != nil {
		return nil, err
	}
	execer, ok := conn.(driver.ExecerContext)
	if !ok {
		_ = conn.Close()
		return nil, errors.New("sqlite connection cannot execute statements")
	}
	attach := fmt.Sprintf("ATTACH DATABASE '%s' AS catalog", strings.ReplaceAll(c.catalog, "'", "''"))
	statements := []string{attach, "PRAGMA catalog.journal_mode=WAL", "PRAGMA catalog.synchronous=NORMAL"}
	for _, statement := range statements {
		if _, err := execer.ExecContext(ctx, statement, nil); err != nil {
			_ = conn.Close()
			return nil, fmt.Errorf("attach catalog: %w", err)
		}
	}
	return conn, nil
}

func (c attachingConnector) Driver() driver.Driver { return c.base.Driver() }

func removeCatalogFiles(dir string) error {
	for _, suffix := range []string{"", "-wal", "-shm"} {
		if err := os.Remove(filepath.Join(dir, catalogFile+suffix)); err != nil && !errors.Is(err, os.ErrNotExist) {
			return fmt.Errorf("remove catalog: %w", err)
		}
	}
	return nil
}

// Close closes both files.
func (s *Store) Close() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.db == nil {
		return nil
	}
	err := s.db.Close()
	s.db = nil
	return err
}

// Rebuild deletes catalog.db and creates it empty. Settings stay.
func (s *Store) Rebuild() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.db != nil {
		_ = s.db.Close()
		s.db = nil
	}
	if err := removeCatalogFiles(s.dir); err != nil {
		return err
	}
	return s.open()
}

// Sizes reports the bytes each file uses on disk, write-ahead logs included.
func (s *Store) Sizes() (durable, rebuildable int64) {
	size := func(name string) int64 {
		var total int64
		for _, suffix := range []string{"", "-wal"} {
			if info, err := os.Stat(filepath.Join(s.dir, name+suffix)); err == nil {
				total += info.Size()
			}
		}
		return total
	}
	return size(durableFile), size(catalogFile)
}

// read runs fn while no Rebuild can close the database under it.
func (s *Store) read(fn func(*sql.DB) error) error {
	s.mu.RLock()
	defer s.mu.RUnlock()
	if s.db == nil {
		return errClosed
	}
	return fn(s.db)
}

// write runs fn in one transaction.
func (s *Store) write(ctx context.Context, fn func(*sql.Tx) error) error {
	return s.read(func(db *sql.DB) error {
		tx, err := db.BeginTx(ctx, nil)
		if err != nil {
			return err
		}
		if err := fn(tx); err != nil {
			_ = tx.Rollback()
			return err
		}
		return tx.Commit()
	})
}

var errClosed = errors.New("catalog is closed")

// ErrNotFound means the requested row does not exist.
var ErrNotFound = errors.New("not found")

// ErrExists means a row with that unique value already exists.
var ErrExists = errors.New("already exists")

func isUniqueViolation(err error) bool {
	return err != nil && strings.Contains(err.Error(), "UNIQUE constraint failed")
}
