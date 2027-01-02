package catalog

import (
	"container/heap"
	"context"
	"database/sql"
	"encoding/binary"
	"math"
	"strings"
	"time"
)

// Vector is one embedding of a file or of one part of it.
type Vector struct {
	Source Source
	Page   int
	At     time.Duration
	Values []float32
}

// Vectors are stored as a float32 scale followed by one signed byte per
// dimension. Embeddings are unit length, so a byte keeps enough precision for
// ranking at a quarter of the space. The model's name is stored with each
// vector, so changing models never mixes spaces.
func encodeVector(values []float32) []byte {
	var peak float32
	for _, v := range values {
		peak = max(peak, float32(math.Abs(float64(v))))
	}
	scale := peak / 127
	out := make([]byte, 4+len(values))
	binary.LittleEndian.PutUint32(out, math.Float32bits(scale))
	if scale == 0 {
		return out
	}
	for i, v := range values {
		out[4+i] = byte(int8(math.Round(float64(v / scale))))
	}
	return out
}

// dot returns the inner product of a stored vector and a query, or false when
// their dimensions differ.
func dot(stored []byte, query []float32) (float32, bool) {
	if len(stored) != 4+len(query) {
		return 0, false
	}
	scale := math.Float32frombits(binary.LittleEndian.Uint32(stored))
	var sum float32
	for i, q := range query {
		sum += float32(int8(stored[4+i])) * q
	}
	return sum * scale, true
}

// Normalize scales values to unit length in place.
func Normalize(values []float32) []float32 {
	var sum float64
	for _, v := range values {
		sum += float64(v) * float64(v)
	}
	if sum == 0 {
		return values
	}
	norm := float32(1 / math.Sqrt(sum))
	for i := range values {
		values[i] *= norm
	}
	return values
}

// SetVectors replaces the file's vectors from sources for model.
func (s *Store) SetVectors(ctx context.Context, fileID int64, model string, sources []Source, vectors []Vector) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		return replaceVectors(ctx, tx, fileID, model, sources, vectors)
	})
}

// SetVectorsForRow replaces the file's vectors only if the row still refers to
// the same file version.
func (s *Store) SetVectorsForRow(ctx context.Context, row Row, model string, sources []Source, vectors []Vector) (bool, error) {
	stored := false
	err := s.write(ctx, func(tx *sql.Tx) error {
		ok, err := fileRowMatches(ctx, tx, row)
		if err != nil || !ok {
			return err
		}
		stored = true
		return replaceVectors(ctx, tx, row.ID, model, sources, vectors)
	})
	return stored, err
}

func replaceVectors(ctx context.Context, tx *sql.Tx, fileID int64, model string, sources []Source, vectors []Vector) error {
	args := []any{fileID, model}
	for _, source := range sources {
		args = append(args, source)
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM catalog.vectors WHERE file_id = ? AND model = ? AND source IN (`+placeholders(len(sources))+`)`, args...); err != nil {
		return err
	}
	for _, v := range vectors {
		at := int64(-1)
		if v.At >= 0 {
			at = v.At.Milliseconds()
		}
		if _, err := tx.ExecContext(ctx, `INSERT INTO catalog.vectors (file_id, model, source, page, at_ms, vec) VALUES (?, ?, ?, ?, ?, ?)`,
			fileID, model, v.Source, v.Page, at, encodeVector(Normalize(v.Values))); err != nil {
			return err
		}
	}
	return nil
}

// VectorHit is a file's closest part to a query.
type VectorHit struct {
	FileID int64
	Source Source
	Page   int
	At     time.Duration
	Score  float32
}

type hitHeap []VectorHit

func (h hitHeap) Len() int           { return len(h) }
func (h hitHeap) Less(i, j int) bool { return h[i].Score < h[j].Score }
func (h hitHeap) Swap(i, j int)      { h[i], h[j] = h[j], h[i] }
func (h *hitHeap) Push(x any)        { *h = append(*h, x.(VectorHit)) }
func (h *hitHeap) Pop() any {
	old := *h
	last := old[len(old)-1]
	*h = old[:len(old)-1]
	return last
}

// Nearest compares query with every vector of model in areas and returns the
// best-scoring file parts above floor, best first, one per file. Vectors are
// read from disk as they are compared, so memory stays flat as the catalog grows.
func (s *Store) Nearest(ctx context.Context, areas []Area, model string, query []float32, includeHidden bool, floor float32, limit int) ([]VectorHit, error) {
	query = Normalize(append([]float32(nil), query...))
	where, args := areaFilter(areas)
	clauses := []string{where, "v.model = ?"}
	args = append(args, model)
	if !includeHidden {
		clauses = append(clauses, "f.hidden = 0", "f.inside_hidden = 0")
	}
	best := map[int64]VectorHit{}
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT v.file_id, v.source, v.page, v.at_ms, v.vec FROM catalog.vectors v JOIN catalog.files f ON f.id = v.file_id WHERE `+strings.Join(clauses, " AND "), args...)
		if err != nil {
			return err
		}
		defer rows.Close()
		// RawBytes reads each vector in place instead of copying it.
		var stored sql.RawBytes
		for rows.Next() {
			var h VectorHit
			var at int64
			if err := rows.Scan(&h.FileID, &h.Source, &h.Page, &at, &stored); err != nil {
				return err
			}
			score, ok := dot(stored, query)
			if !ok || score < floor {
				continue
			}
			if previous, seen := best[h.FileID]; seen && previous.Score >= score {
				continue
			}
			h.Score = score
			h.At = -1
			if at >= 0 {
				h.At = time.Duration(at) * time.Millisecond
			}
			best[h.FileID] = h
		}
		return rows.Err()
	})
	if err != nil {
		return nil, err
	}
	top := &hitHeap{}
	for _, h := range best {
		heap.Push(top, h)
		if top.Len() > limit {
			heap.Pop(top)
		}
	}
	hits := make([]VectorHit, top.Len())
	for i := len(hits) - 1; i >= 0; i-- {
		hits[i] = heap.Pop(top).(VectorHit)
	}
	return hits, nil
}

// VectorCount reports how many vectors of model exist, and how many in all.
func (s *Store) VectorCount(ctx context.Context, model string) (forModel, all int, err error) {
	err = s.read(func(db *sql.DB) error {
		return db.QueryRowContext(ctx, `SELECT coalesce(sum(model = ?), 0), count(*) FROM catalog.vectors`, model).Scan(&forModel, &all)
	})
	return forModel, all, err
}

// HasVectors reports whether at least one vector of model exists inside areas.
func (s *Store) HasVectors(ctx context.Context, areas []Area, model string) (bool, error) {
	if len(areas) == 0 || model == "" {
		return false, nil
	}
	where, args := areaFilter(areas)
	args = append(args, model)
	var found int
	err := s.read(func(db *sql.DB) error {
		err := db.QueryRowContext(ctx, `SELECT 1 FROM catalog.vectors v JOIN catalog.files f ON f.id = v.file_id WHERE `+where+` AND v.model = ? LIMIT 1`, args...).Scan(&found)
		if err == sql.ErrNoRows {
			return nil
		}
		return err
	})
	return found == 1, err
}

// Task is queued work for a processor.
type Task string

const (
	// TaskEmbed sends text, images, audio or video to the search model.
	TaskEmbed Task = "embed"
	// TaskRead asks the reading model for the words in a scan or a recording.
	TaskRead Task = "read"
)

type TaskState int

const (
	TaskQueued TaskState = iota
	TaskDone
	TaskFailed
)

// Queue adds tasks for files unless the same work is already done for this
// processor and model, recorded in doneFor.
func (s *Store) Queue(ctx context.Context, task Task, ids []int64, doneFor string) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		for _, id := range ids {
			if _, err := tx.ExecContext(ctx, `INSERT INTO catalog.tasks (file_id, task, state) VALUES (?, ?, 0)
				ON CONFLICT (file_id, task) DO UPDATE SET state = 0, attempts = 0, error = '' WHERE done_for != ? OR state = 2`, id, task, doneFor); err != nil {
				return err
			}
		}
		return nil
	})
}

// Next returns up to limit queued tasks of kind, oldest file first.
func (s *Store) Next(ctx context.Context, task Task, limit int) ([]int64, error) {
	var ids []int64
	err := s.read(func(db *sql.DB) error {
		rows, err := db.QueryContext(ctx, `SELECT file_id FROM catalog.tasks WHERE state = 0 AND task = ? ORDER BY file_id LIMIT ?`, task, limit)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			var id int64
			if err := rows.Scan(&id); err != nil {
				return err
			}
			ids = append(ids, id)
		}
		return rows.Err()
	})
	return ids, err
}

// Finish records a task's outcome. A failed task is retried up to three times.
func (s *Store) Finish(ctx context.Context, id int64, task Task, doneFor string, failure error) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		if failure == nil {
			_, err := tx.ExecContext(ctx, `UPDATE catalog.tasks SET state = 1, error = '', done_for = ? WHERE file_id = ? AND task = ?`, doneFor, id, task)
			return err
		}
		message := failure.Error()
		if len(message) > 500 {
			message = message[:500]
		}
		_, err := tx.ExecContext(ctx, `UPDATE catalog.tasks SET attempts = attempts + 1, error = ?, state = CASE WHEN attempts + 1 >= 3 THEN 2 ELSE 0 END WHERE file_id = ? AND task = ?`, message, id, task)
		return err
	})
}

// Waiting counts queued tasks.
func (s *Store) Waiting(ctx context.Context) (int, error) {
	var n int
	err := s.read(func(db *sql.DB) error {
		return db.QueryRowContext(ctx, `SELECT count(*) FROM catalog.tasks WHERE state = 0`).Scan(&n)
	})
	return n, err
}

// RequeueStaleTasks marks completed tasks queued again for the given approved
// folders when the active processor or model changed since they ran.
func (s *Store) RequeueStaleTasks(ctx context.Context, folders []int64, embedDoneFor, readDoneFor string) error {
	if len(folders) == 0 {
		return nil
	}
	return s.write(ctx, func(tx *sql.Tx) error {
		args := []any{TaskEmbed, embedDoneFor, TaskRead, readDoneFor}
		for _, id := range folders {
			args = append(args, id)
		}
		_, err := tx.ExecContext(ctx, `UPDATE catalog.tasks SET state = 0, attempts = 0, error = ''
			WHERE state = 1 AND ((task = ? AND done_for != ?) OR (task = ? AND done_for != ?))
			AND file_id IN (SELECT id FROM catalog.files WHERE folder_id IN (`+placeholders(len(folders))+`))`,
			args...)
		return err
	})
}

// DropTask removes a single queued task without marking it complete for the
// active processor, so later consent can still queue the file.
func (s *Store) DropTask(ctx context.Context, id int64, task Task) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		_, err := tx.ExecContext(ctx, `DELETE FROM catalog.tasks WHERE file_id = ? AND task = ? AND state = 0`, id, task)
		return err
	})
}

// DropQueued forgets queued work that no longer has consent.
func (s *Store) DropQueued(ctx context.Context) error {
	return s.write(ctx, func(tx *sql.Tx) error {
		_, err := tx.ExecContext(ctx, `DELETE FROM catalog.tasks WHERE state = 0`)
		return err
	})
}
