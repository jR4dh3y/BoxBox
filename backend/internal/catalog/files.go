package catalog

import (
	"context"
	"database/sql"
	"errors"
	"path"
	"strings"
	"time"
)

// Kind groups files the way the gallery and filters do.
type Kind string

const (
	KindFolder   Kind = "folder"
	KindImage    Kind = "image"
	KindVideo    Kind = "video"
	KindAudio    Kind = "audio"
	KindPDF      Kind = "pdf"
	KindDocument Kind = "document"
	KindText     Kind = "text"
	KindArchive  Kind = "archive"
	KindOther    Kind = "other"
)

var Kinds = []Kind{KindFolder, KindImage, KindVideo, KindAudio, KindPDF, KindDocument, KindText, KindArchive, KindOther}

func (k Kind) Valid() bool {
	for _, kind := range Kinds {
		if k == kind {
			return true
		}
	}
	return false
}

// DetailsState says whether a file's contents were read for the catalog.
type DetailsState int

const (
	DetailsPending DetailsState = iota
	DetailsDone
	DetailsFailed
	// DetailsSkipped means BoxBox reads only names here: the folder is set
	// to names only, or the entry is hidden.
	DetailsSkipped
)

// Entry is what a directory listing says about one item.
type Entry struct {
	Folder       int64
	Rel          string
	Name         string
	IsDir        bool
	Size         int64
	ModTime      time.Time
	Device       uint64
	Inode        uint64
	Kind         Kind
	Hidden       bool
	InsideHidden bool
}

// Details is what reading a file's contents found.
type Details struct {
	State  DetailsState
	Mime   string
	Taken  *time.Time
	Width  int
	Height int
	// Duration of audio or video.
	Duration time.Duration
	Camera   string
}

// Row is one cataloged item.
type Row struct {
	ID int64
	Entry
	Details
	// When is the capture time, or the modified time when the file records
	// none, as a local wall clock.
	When time.Time
}

// Floating turns an instant into this server's wall-clock time, stored as if
// it were UTC. Photos record a wall clock without a zone, so days and months
// group the way the person who took them saw them.
func Floating(t time.Time) time.Time {
	local := t.In(time.Local)
	y, m, d := local.Date()
	return time.Date(y, m, d, local.Hour(), local.Minute(), local.Second(), local.Nanosecond(), time.UTC)
}

func whenMillis(e Entry, d Details) int64 {
	if d.Taken != nil {
		return d.Taken.UnixMilli()
	}
	return Floating(e.ModTime).UnixMilli()
}

// monthOf is the gallery month of a floating time, as yyyymm, so the date
// rail counts with an index instead of formatting every row.
func monthOf(whenMS int64) int {
	t := time.UnixMilli(whenMS).UTC()
	return t.Year()*100 + int(t.Month())
}

// Parent returns the parent of a relative path, "" at the top of a folder.
func Parent(rel string) string {
	parent := path.Dir(rel)
	if parent == "." {
		return ""
	}
	return parent
}

// Join appends name to a relative directory path.
func Join(dir, name string) string {
	if dir == "" {
		return name
	}
	return dir + "/" + name
}

const rowColumns = `f.id, f.folder_id, f.rel, f.name, f.is_dir, f.size, f.mtime, f.device, f.inode, f.kind, f.hidden, f.inside_hidden,
	f.details, f.mime, f.taken, f.width, f.height, f.duration_ms, f.camera, f.when_ms`

func scanRow(row scanner) (Row, error) {
	var r Row
	var mtime, when int64
	var taken sql.NullInt64
	var duration int64
	err := row.Scan(&r.ID, &r.Folder, &r.Rel, &r.Name, &r.IsDir, &r.Size, &mtime, &r.Device, &r.Inode, &r.Kind, &r.Hidden, &r.InsideHidden,
		&r.State, &r.Mime, &taken, &r.Width, &r.Height, &duration, &r.Camera, &when)
	if err != nil {
		return r, err
	}
	r.ModTime = time.Unix(0, mtime)
	r.Duration = time.Duration(duration) * time.Millisecond
	r.When = time.UnixMilli(when).UTC()
	if taken.Valid {
		t := time.UnixMilli(taken.Int64).UTC()
		r.Taken = &t
	}
	return r, nil
}

func scanRows(rows *sql.Rows) ([]Row, error) {
	defer rows.Close()
	var list []Row
	for rows.Next() {
		r, err := scanRow(rows)
		if err != nil {
			return nil, err
		}
		list = append(list, r)
	}
	return list, rows.Err()
}

// Children lists the cataloged items directly inside dir of folder.
func (s *Store) Children(ctx context.Context, folder int64, dir string) ([]Row, error) {
	var list []Row
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT `+rowColumns+` FROM catalog.files f WHERE f.folder_id = ? AND f.parent = ?`, folder, dir)
		if err != nil {
			return err
		}
		list, err = scanRows(rows)
		return err
	})
	return list, err
}

// Lookup returns the row at rel, or ErrNotFound.
func (s *Store) Lookup(ctx context.Context, folder int64, rel string) (Row, error) {
	var r Row
	err := s.read(func(db *sql.DB) error {
		var err error
		r, err = scanRow(db.QueryRowContext(ctx, `SELECT `+rowColumns+` FROM catalog.files f WHERE f.folder_id = ? AND f.rel = ?`, folder, rel))
		if errors.Is(err, sql.ErrNoRows) {
			return ErrNotFound
		}
		return err
	})
	return r, err
}

// Rows returns rows by ID, in no particular order.
func (s *Store) Rows(ctx context.Context, ids []int64) ([]Row, error) {
	if len(ids) == 0 {
		return nil, nil
	}
	var list []Row
	err := s.read(func(db *sql.DB) error {
		args := make([]any, len(ids))
		for i, id := range ids {
			args[i] = id
		}
		rows, err := db.QueryContext(ctx, `SELECT `+rowColumns+` FROM catalog.files f WHERE f.id IN (`+placeholders(len(ids))+`)`, args...)
		if err != nil {
			return err
		}
		list, err = scanRows(rows)
		return err
	})
	return list, err
}

func placeholders(n int) string {
	if n == 0 {
		return ""
	}
	return strings.Repeat("?,", n-1) + "?"
}

// Reconciled reports what a directory reconcile changed.
type Reconciled struct {
	// Changed are files whose contents need reading: new, or a different
	// size, time or identity than last time.
	Changed []int64
	// NewDirs are folders seen for the first time.
	NewDirs []string
	// Hidden are folders that became hidden or shown, so everything inside
	// them needs its inside-hidden mark updated.
	Hidden []HiddenChange
	// Removed is how many items, subtrees included, are gone.
	Removed int
}

// HiddenChange is a folder whose contents now are, or are no longer, hidden.
type HiddenChange struct {
	Rel    string
	Inside bool
}

// Reconcile makes the catalog's children of dir match entries exactly.
// Folders that vanished lose their whole subtree.
func (s *Store) Reconcile(ctx context.Context, folder int64, dir string, entries []Entry) (Reconciled, error) {
	var result Reconciled
	err := s.write(ctx, func(tx *sql.Tx) error {
		existing := map[string]Row{}
		rows, err := tx.QueryContext(ctx, `SELECT `+rowColumns+` FROM catalog.files f WHERE f.folder_id = ? AND f.parent = ?`, folder, dir)
		if err != nil {
			return err
		}
		list, err := scanRows(rows)
		if err != nil {
			return err
		}
		for _, r := range list {
			existing[r.Name] = r
		}
		for _, e := range entries {
			old, found := existing[e.Name]
			delete(existing, e.Name)
			if found && old.IsDir != e.IsDir {
				n, err := deleteTree(ctx, tx, folder, old.Rel)
				if err != nil {
					return err
				}
				result.Removed += n
				found = false
			}
			id, changed, err := upsert(ctx, tx, e, old, found)
			if err != nil {
				return err
			}
			if changed && !e.IsDir {
				result.Changed = append(result.Changed, id)
			}
			if e.IsDir && !found {
				result.NewDirs = append(result.NewDirs, e.Rel)
			}
			if e.IsDir && found && (old.Hidden || old.InsideHidden) != (e.Hidden || e.InsideHidden) {
				if err := markHiddenBelow(ctx, tx, folder, e.Rel, e.Hidden || e.InsideHidden); err != nil {
					return err
				}
				result.Hidden = append(result.Hidden, HiddenChange{Rel: e.Rel, Inside: e.Hidden || e.InsideHidden})
			}
		}
		for _, gone := range existing {
			n, err := deleteTree(ctx, tx, folder, gone.Rel)
			if err != nil {
				return err
			}
			result.Removed += n
		}
		return nil
	})
	return result, err
}

// Put records one entry without touching its siblings.
func (s *Store) Put(ctx context.Context, e Entry) (id int64, changed bool, err error) {
	err = s.write(ctx, func(tx *sql.Tx) error {
		old, err := scanRow(tx.QueryRowContext(ctx, `SELECT `+rowColumns+` FROM catalog.files f WHERE f.folder_id = ? AND f.rel = ?`, e.Folder, e.Rel))
		found := err == nil
		if err != nil && !errors.Is(err, sql.ErrNoRows) {
			return err
		}
		if found && old.IsDir != e.IsDir {
			if _, err := deleteTree(ctx, tx, e.Folder, old.Rel); err != nil {
				return err
			}
			found = false
		}
		id, changed, err = upsert(ctx, tx, e, old, found)
		return err
	})
	return id, changed, err
}

// upsert writes e. A file whose size, time or identity changed loses what was
// read from it, so its contents are read again.
func upsert(ctx context.Context, tx *sql.Tx, e Entry, old Row, found bool) (int64, bool, error) {
	mtime := e.ModTime.UnixNano()
	if !found {
		state := DetailsPending
		if e.IsDir {
			state = DetailsDone
		}
		when := whenMillis(e, Details{})
		result, err := tx.ExecContext(ctx, `INSERT INTO catalog.files (folder_id, rel, parent, name, is_dir, size, mtime, device, inode, kind, hidden, inside_hidden, details, when_ms, month)
			VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
			e.Folder, e.Rel, Parent(e.Rel), e.Name, e.IsDir, e.Size, mtime, e.Device, e.Inode, e.Kind, e.Hidden, e.InsideHidden, state, when, monthOf(when))
		if err != nil {
			return 0, false, err
		}
		id, err := result.LastInsertId()
		return id, true, err
	}
	contentChanged := !e.IsDir && (old.Size != e.Size || old.ModTime.UnixNano() != mtime || old.Inode != e.Inode || old.Device != e.Device || old.Kind != e.Kind)
	same := !contentChanged && old.Hidden == e.Hidden && old.InsideHidden == e.InsideHidden && old.ModTime.UnixNano() == mtime
	if same {
		return old.ID, false, nil
	}
	if !contentChanged {
		unhidden := !e.IsDir && (old.Hidden || old.InsideHidden) && !e.Hidden && !e.InsideHidden
		_, err := tx.ExecContext(ctx, `UPDATE catalog.files SET mtime = ?, hidden = ?, inside_hidden = ?, device = ?, inode = ?,
			details = CASE WHEN ? AND details = ? THEN ? ELSE details END WHERE id = ?`,
			mtime, e.Hidden, e.InsideHidden, e.Device, e.Inode, unhidden, DetailsSkipped, DetailsPending, old.ID)
		return old.ID, unhidden && old.State == DetailsSkipped, err
	}
	when := whenMillis(e, Details{})
	_, err := tx.ExecContext(ctx, `UPDATE catalog.files SET size = ?, mtime = ?, device = ?, inode = ?, kind = ?, hidden = ?, inside_hidden = ?,
		details = 0, mime = '', taken = NULL, width = 0, height = 0, duration_ms = 0, camera = '', when_ms = ?, month = ? WHERE id = ?`,
		e.Size, mtime, e.Device, e.Inode, e.Kind, e.Hidden, e.InsideHidden, when, monthOf(when), old.ID)
	if err != nil {
		return 0, false, err
	}
	return old.ID, true, forgetDerived(ctx, tx, old.ID)
}

func forgetDerived(ctx context.Context, tx *sql.Tx, id int64) error {
	for _, table := range []string{"catalog.parts", "catalog.vectors", "catalog.tasks"} {
		if _, err := tx.ExecContext(ctx, `DELETE FROM `+table+` WHERE file_id = ?`, id); err != nil {
			return err
		}
	}
	return nil
}

// deleteTree removes rel and everything below it.
func deleteTree(ctx context.Context, tx *sql.Tx, folder int64, rel string) (int, error) {
	result, err := tx.ExecContext(ctx, `DELETE FROM catalog.files WHERE folder_id = ?1 AND (rel = ?2 OR substr(rel, 1, length(?2) + 1) = ?2 || '/')`, folder, rel)
	if err != nil {
		return 0, err
	}
	n, _ := result.RowsAffected()
	return int(n), nil
}

// Remove deletes rel and its subtree.
func (s *Store) Remove(ctx context.Context, folder int64, rel string) (int, error) {
	removed := 0
	err := s.write(ctx, func(tx *sql.Tx) error {
		var err error
		removed, err = deleteTree(ctx, tx, folder, rel)
		return err
	})
	return removed, err
}

// Move renames rel, and everything below it, to newRel in the same folder.
// What was read from the files stays, since their contents did not change.
func (s *Store) Move(ctx context.Context, folder int64, rel, newRel string) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		if _, err := deleteTree(ctx, tx, folder, newRel); err != nil {
			return err
		}
		if _, err := tx.ExecContext(ctx, `UPDATE catalog.files SET rel = ?, parent = ?, name = ? WHERE folder_id = ? AND rel = ?`,
			newRel, Parent(newRel), path.Base(newRel), folder, rel); err != nil {
			return err
		}
		prefix := rel + "/"
		_, err := tx.ExecContext(ctx, `UPDATE catalog.files SET rel = ?1 || substr(rel, length(?2) + 1),
			parent = CASE WHEN parent = ?4 THEN ?5 ELSE ?1 || substr(parent, length(?2) + 1) END
			WHERE folder_id = ?3 AND substr(rel, 1, length(?2)) = ?2`, newRel+"/", prefix, folder, rel, newRel)
		return err
	})
}

// SetHiddenBelow marks everything below dir as inside a hidden folder, or not.
func (s *Store) SetHiddenBelow(ctx context.Context, folder int64, dir string, inside bool) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		return markHiddenBelow(ctx, tx, folder, dir, inside)
	})
}

func markHiddenBelow(ctx context.Context, tx *sql.Tx, folder int64, dir string, inside bool) error {
	_, err := tx.ExecContext(ctx, `UPDATE catalog.files SET inside_hidden = ?1 WHERE folder_id = ?2 AND substr(rel, 1, length(?3) + 1) = ?3 || '/'`, inside, folder, dir)
	if err != nil || inside {
		return err
	}
	// Folders below that are hidden themselves keep hiding what they hold.
	_, err = tx.ExecContext(ctx, `UPDATE catalog.files SET inside_hidden = 1 WHERE folder_id = ?1 AND substr(rel, 1, length(?2) + 1) = ?2 || '/'
		AND EXISTS (SELECT 1 FROM catalog.files h WHERE h.folder_id = ?1 AND h.is_dir = 1 AND h.hidden = 1
			AND substr(h.rel, 1, length(?2) + 1) = ?2 || '/' AND substr(catalog.files.rel, 1, length(h.rel) + 1) = h.rel || '/')`, folder, dir)
	if err != nil {
		return err
	}
	// Files that just became visible need their contents read if skipped while hidden.
	_, err = tx.ExecContext(ctx, `UPDATE catalog.files SET details = ?1
		WHERE folder_id = ?2 AND is_dir = 0 AND hidden = 0 AND inside_hidden = 0 AND details = ?3
		AND substr(rel, 1, length(?4) + 1) = ?4 || '/'`, DetailsPending, folder, DetailsSkipped, dir)
	return err
}

// Dirs returns every cataloged folder of folder with its modified time, so a
// poll can list only folders whose time changed.
func (s *Store) Dirs(ctx context.Context, folder int64) (map[string]time.Time, error) {
	dirs := map[string]time.Time{}
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT rel, mtime FROM catalog.files WHERE folder_id = ? AND is_dir = 1`, folder)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var rel string
			var mtime int64
			if err := rows.Scan(&rel, &mtime); err != nil {
				return err
			}
			dirs[rel] = time.Unix(0, mtime)
		}
		return rows.Err()
	})
	return dirs, err
}

// FolderFiles pages through a folder's read files by ID.
func (s *Store) FolderFiles(ctx context.Context, folder, after int64, limit int) ([]Row, error) {
	var list []Row
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT `+rowColumns+` FROM catalog.files f WHERE f.folder_id = ? AND f.id > ? AND f.is_dir = 0 AND f.details = 1 ORDER BY f.id LIMIT ?`, folder, after, limit)
		if err != nil {
			return err
		}
		list, err = scanRows(rows)
		return err
	})
	return list, err
}

// PendingDetails returns files whose contents were not read yet.
func (s *Store) PendingDetails(ctx context.Context, limit int) ([]Row, error) {
	var list []Row
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT `+rowColumns+` FROM catalog.files f WHERE f.details = 0 AND f.is_dir = 0 ORDER BY f.id LIMIT ?`, limit)
		if err != nil {
			return err
		}
		list, err = scanRows(rows)
		return err
	})
	return list, err
}

// Part is text found in a file: a page of a PDF, a slide, a stretch of a
// recording, or the words in a photo.
type Part struct {
	Source Source
	Page   int
	// At is the position in audio or video; negative when it does not apply.
	At   time.Duration
	Body string
}

// Source says where a part's words came from.
type Source string

const (
	SourceText   Source = "text"
	SourcePDF    Source = "pdf"
	SourceOCR    Source = "ocr"
	SourceSpeech Source = "speech"
	SourceTags   Source = "tags"
	// SourceMedia marks a vector made from the image, audio or video itself.
	SourceMedia Source = "media"
)

// SetDetails records what reading the file found, if the file is still the
// version that was read. It replaces the file's parts from sources.
func (s *Store) SetDetails(ctx context.Context, id int64, read Entry, d Details, parts []Part) (bool, error) {
	stored := false
	err := s.write(ctx, func(tx *sql.Tx) error {
		var taken any
		if d.Taken != nil {
			taken = d.Taken.UnixMilli()
		}
		when := whenMillis(read, d)
		query := `UPDATE catalog.files SET details = ?, mime = ?, taken = ?, width = ?, height = ?, duration_ms = ?, camera = ?, when_ms = ?, month = ?,
			details_mtime = mtime, details_size = size WHERE id = ? AND mtime = ? AND size = ?`
		if d.State != DetailsSkipped {
			query += ` AND EXISTS (SELECT 1 FROM main.indexed_folders idx WHERE idx.id = folder_id AND idx.read_contents = 1)`
		}
		result, err := tx.ExecContext(ctx, query,
			d.State, d.Mime, taken, d.Width, d.Height, d.Duration.Milliseconds(), d.Camera, when, monthOf(when), id, read.ModTime.UnixNano(), read.Size)
		if err != nil {
			return err
		}
		if n, _ := result.RowsAffected(); n == 0 {
			return nil
		}
		stored = true
		return replaceParts(ctx, tx, id, []Source{SourceText, SourcePDF, SourceTags}, parts)
	})
	return stored, err
}

// ResetFolderDetails updates existing rows when a folder's ReadContents setting
// flips: turning it on queues previously skipped or failed files for reading;
// turning it off drops extracted text, derived data and metadata at once.
func (s *Store) ResetFolderDetails(ctx context.Context, folder int64, read bool) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		if read {
			_, err := tx.ExecContext(ctx, `UPDATE catalog.files SET details = ? WHERE folder_id = ? AND is_dir = 0 AND details != ?`,
				DetailsPending, folder, DetailsDone)
			return err
		}
		for _, table := range []string{"catalog.parts", "catalog.vectors", "catalog.tasks"} {
			if _, err := tx.ExecContext(ctx, `DELETE FROM `+table+` WHERE file_id IN (SELECT id FROM catalog.files WHERE folder_id = ?)`, folder); err != nil {
				return err
			}
		}
		rows, err := tx.QueryContext(ctx, `SELECT id, mtime FROM catalog.files WHERE folder_id = ? AND is_dir = 0 AND taken IS NOT NULL`, folder)
		if err != nil {
			return err
		}
		type resetWhen struct {
			id    int64
			when  int64
			month int
		}
		var resets []resetWhen
		for rows.Next() {
			var id, mtime int64
			if err := rows.Scan(&id, &mtime); err != nil {
				_ = rows.Close()
				return err
			}
			when := Floating(time.Unix(0, mtime)).UnixMilli()
			resets = append(resets, resetWhen{id: id, when: when, month: monthOf(when)})
		}
		if err := rows.Close(); err != nil {
			return err
		}
		if err := rows.Err(); err != nil {
			return err
		}
		if _, err := tx.ExecContext(ctx, `UPDATE catalog.files SET details = ?, mime = '', taken = NULL, width = 0, height = 0, duration_ms = 0, camera = '' WHERE folder_id = ? AND is_dir = 0`,
			DetailsSkipped, folder); err != nil {
			return err
		}
		for _, r := range resets {
			if _, err := tx.ExecContext(ctx, `UPDATE catalog.files SET when_ms = ?, month = ? WHERE id = ?`, r.when, r.month, r.id); err != nil {
				return err
			}
		}
		return nil
	})
}

func fileRowMatches(ctx context.Context, tx *sql.Tx, row Row) (bool, error) {
	var ok int
	err := tx.QueryRowContext(ctx, `SELECT 1 FROM catalog.files WHERE id = ? AND folder_id = ? AND rel = ? AND size = ? AND mtime = ? AND device = ? AND inode = ?`,
		row.ID, row.Folder, row.Rel, row.Size, row.ModTime.UnixNano(), row.Device, row.Inode).Scan(&ok)
	if errors.Is(err, sql.ErrNoRows) {
		return false, nil
	}
	return ok == 1, err
}

// AddParts replaces the file's parts from the given sources, as reading a
// scan or a recording does after the file's own text.
func (s *Store) AddParts(ctx context.Context, id int64, sources []Source, parts []Part) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		return replaceParts(ctx, tx, id, sources, parts)
	})
}

// AddPartsForRow replaces the file's parts only if the row still refers to
// the same file version, preventing stale model work from writing onto a
// replaced file or a reused ID after a rebuild.
func (s *Store) AddPartsForRow(ctx context.Context, row Row, sources []Source, parts []Part) (bool, error) {
	stored := false
	err := s.write(ctx, func(tx *sql.Tx) error {
		ok, err := fileRowMatches(ctx, tx, row)
		if err != nil || !ok {
			return err
		}
		stored = true
		return replaceParts(ctx, tx, row.ID, sources, parts)
	})
	return stored, err
}

func replaceParts(ctx context.Context, tx *sql.Tx, id int64, sources []Source, parts []Part) error {
	args := []any{id}
	for _, source := range sources {
		args = append(args, source)
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM catalog.parts WHERE file_id = ? AND source IN (`+placeholders(len(sources))+`)`, args...); err != nil {
		return err
	}
	for _, p := range parts {
		at := int64(-1)
		if p.At >= 0 {
			at = p.At.Milliseconds()
		}
		if _, err := tx.ExecContext(ctx, `INSERT INTO catalog.parts (file_id, source, page, at_ms, body) VALUES (?, ?, ?, ?, ?)`, id, p.Source, p.Page, at, p.Body); err != nil {
			return err
		}
	}
	return nil
}

// Parts returns a file's parts in page and time order.
func (s *Store) Parts(ctx context.Context, id int64) ([]Part, error) {
	var parts []Part
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT source, page, at_ms, body FROM catalog.parts WHERE file_id = ? ORDER BY page, at_ms, id`, id)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var p Part
			var at int64
			if err := rows.Scan(&p.Source, &p.Page, &at, &p.Body); err != nil {
				return err
			}
			p.At = -1
			if at >= 0 {
				p.At = time.Duration(at) * time.Millisecond
			}
			parts = append(parts, p)
		}
		return rows.Err()
	})
	return parts, err
}

// FolderState is how far the first scan of a folder got.
type FolderState struct {
	ScannedAt time.Time
	Complete  bool
}

func (s *Store) FolderStates(ctx context.Context) (map[int64]FolderState, error) {
	states := map[int64]FolderState{}
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT folder_id, scanned_at, complete FROM catalog.folder_state`)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var id, at int64
			var st FolderState
			if err := rows.Scan(&id, &at, &st.Complete); err != nil {
				return err
			}
			st.ScannedAt = fromMillis(at)
			states[id] = st
		}
		return rows.Err()
	})
	return states, err
}

func (s *Store) SetFolderState(ctx context.Context, folder int64, st FolderState) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		_, err := tx.ExecContext(ctx, `INSERT INTO catalog.folder_state (folder_id, scanned_at, complete) VALUES (?, ?, ?)
			ON CONFLICT (folder_id) DO UPDATE SET scanned_at = excluded.scanned_at, complete = excluded.complete`, folder, millis(st.ScannedAt), st.Complete)
		return err
	})
}

// Counts is how many items a folder holds and how many still wait for reading.
type Counts struct {
	Files   int
	Pending int
}

func (s *Store) Counts(ctx context.Context) (map[int64]Counts, error) {
	counts := map[int64]Counts{}
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT folder_id, count(*), sum(CASE WHEN details = 0 AND is_dir = 0 THEN 1 ELSE 0 END) FROM catalog.files GROUP BY folder_id`)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var id int64
			var c Counts
			if err := rows.Scan(&id, &c.Files, &c.Pending); err != nil {
				return err
			}
			counts[id] = c
		}
		return rows.Err()
	})
	return counts, err
}

// ForgetProcessed deletes what a processor produced, the words it read and
// every vector, for one folder or, with folder 0, for all. What BoxBox read
// itself (names, dates, a document's own text) stays.
func (s *Store) ForgetProcessed(ctx context.Context, folder int64) error {
	err := s.write(ctx, func(tx *sql.Tx) error {
		scope, args := "", []any{}
		if folder != 0 {
			scope, args = ` AND file_id IN (SELECT id FROM catalog.files WHERE folder_id = ?)`, []any{folder}
		}
		statements := []string{
			`DELETE FROM catalog.parts WHERE source IN ('ocr', 'speech')` + scope,
			`DELETE FROM catalog.vectors WHERE 1 = 1` + scope,
			`DELETE FROM catalog.tasks WHERE 1 = 1` + scope,
		}
		for _, statement := range statements {
			if _, err := tx.ExecContext(ctx, statement, args...); err != nil {
				return err
			}
		}
		return nil
	})
	if err != nil {
		return err
	}
	return s.read(func(db *sql.DB) error {
		_, err := db.ExecContext(ctx, `PRAGMA catalog.incremental_vacuum`)
		return err
	})
}
