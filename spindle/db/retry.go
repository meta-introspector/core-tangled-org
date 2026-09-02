package db

import (
	"errors"
	"time"

	"github.com/mattn/go-sqlite3"
)

const sqliteRetryAttempts = 4

func isSQLiteBusy(err error) bool {
	var sqliteErr sqlite3.Error
	if !errors.As(err, &sqliteErr) {
		return false
	}
	return sqliteErr.Code == sqlite3.ErrBusy || sqliteErr.Code == sqlite3.ErrLocked
}

func retrySQLite(fn func() error) error {
	var err error
	for attempt := 0; attempt < sqliteRetryAttempts; attempt++ {
		err = fn()
		if !isSQLiteBusy(err) || attempt == sqliteRetryAttempts-1 {
			return err
		}
		time.Sleep(time.Duration(10*(1<<attempt)) * time.Millisecond)
	}
	return err
}
