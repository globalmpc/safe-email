CREATE TABLE IF NOT EXISTS ingestion (
  id TEXT PRIMARY KEY,
  mailbox_id TEXT NOT NULL,
  message_id TEXT NOT NULL,
  created_at TEXT,
  expires_at INTEGER NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('pending', 'stored', 'expired')),
  UNIQUE (mailbox_id, message_id)
) STRICT;
CREATE TABLE IF NOT EXISTS watch_checkpoint (
  mailbox TEXT NOT NULL, subjects TEXT NOT NULL, after_second INTEGER NOT NULL,
  PRIMARY KEY (mailbox, subjects)
) STRICT;
CREATE TABLE IF NOT EXISTS watch_complete (
  mailbox TEXT NOT NULL, message_id TEXT NOT NULL,
  PRIMARY KEY (mailbox, message_id)
) STRICT;
CREATE TABLE IF NOT EXISTS watch_held (
  mailbox TEXT NOT NULL, message_id TEXT NOT NULL,
  stage TEXT NOT NULL CHECK (stage IN ('fetch', 'process')),
  PRIMARY KEY (mailbox, message_id)
) STRICT;
CREATE INDEX IF NOT EXISTS ingestion_expiry ON ingestion (expires_at)
  WHERE status <> 'expired';
