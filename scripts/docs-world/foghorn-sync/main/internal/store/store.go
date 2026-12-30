// Package store keeps every change of a berth in SQLite.
package store

import (
	"database/sql"
	"time"

	"foghorn-sync/internal/cleat"
)

// Store is the log of the berths.
type Store struct {
	db *sql.DB
}

// Open makes the table where there is none.
func Open(path string) (*Store, error) {
	db, err := sql.Open("sqlite3", path)
	if err != nil {
		return nil, err
	}
	const table = `CREATE TABLE IF NOT EXISTS berth_log (at INTEGER NOT NULL, berth INTEGER NOT NULL, state TEXT NOT NULL)`
	if _, err := db.Exec(table); err != nil {
		db.Close()
		return nil, err
	}
	return &Store{db: db}, nil
}

// Record adds one change.
func (s *Store) Record(at time.Time, berth int, state cleat.State) error {
	_, err := s.db.Exec(`INSERT INTO berth_log (at, berth, state) VALUES (?, ?, ?)`, at.Unix(), berth, state.String())
	return err
}

func (s *Store) Close() error {
	return s.db.Close()
}
