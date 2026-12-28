CREATE TABLE reports (
  id          TEXT PRIMARY KEY,
  kind        TEXT NOT NULL CHECK (kind IN ('feedback', 'crash')),
  status      TEXT NOT NULL DEFAULT 'new' CHECK (status IN ('new', 'seen', 'done')),
  received_at INTEGER NOT NULL,
  at          TEXT NOT NULL,
  version     TEXT NOT NULL,
  commit_sha  TEXT NOT NULL,
  platform    TEXT NOT NULL,
  os          TEXT NOT NULL,
  arch        TEXT NOT NULL,
  email       TEXT,
  message     TEXT NOT NULL,
  log         TEXT,
  thread      TEXT,
  backtrace   TEXT,
  fingerprint TEXT
);

CREATE INDEX reports_received ON reports (received_at);
CREATE INDEX reports_list ON reports (kind, status, received_at);
CREATE INDEX reports_crash ON reports (fingerprint, received_at) WHERE fingerprint IS NOT NULL;
