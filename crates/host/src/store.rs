use anyhow::{ensure, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, TransactionBehavior};
use std::os::unix::fs::OpenOptionsExt;
use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::{Path, PathBuf},
    time::Duration,
};
use uuid::Uuid;

pub fn private(path: &Path) -> Result<()> {
    ensure!(path.is_absolute(), "storage directory must be absolute");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    check_private(path)
}

fn check_private(path: &Path) -> Result<()> {
    let m = fs::symlink_metadata(path)?;
    ensure!(
        m.is_dir() && m.mode() & 0o077 == 0 && m.uid() == unsafe { libc::geteuid() },
        "storage directory must be private and owned by this account"
    );
    Ok(())
}
#[derive(Debug)]
pub struct OriginalUnavailable;

impl std::fmt::Display for OriginalUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ingestion is missing, pending, or expired")
    }
}

impl std::error::Error for OriginalUnavailable {}

pub struct Store {
    pub db: Connection,
    pub dir: PathBuf,
}
impl Store {
    pub fn open(dir: PathBuf) -> Result<Self> {
        private(&dir)?;
        let mut db = Connection::open(dir.join("ingestion.sqlite"))?;
        db.busy_timeout(Duration::from_secs(5))?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(include_str!("schema.sql"))?;
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('ingestion') WHERE name='created_at')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            tx.execute_batch("ALTER TABLE ingestion ADD COLUMN created_at TEXT")?;
        }
        tx.commit()?;
        Ok(Self { db, dir })
    }
    pub fn store(
        &mut self,
        mail: &str,
        msg: &str,
        bytes: &[u8],
        ttl: i64,
    ) -> Result<(String, bool)> {
        ensure!(
            ttl > 0 && !bytes.is_empty(),
            "invalid retention or empty MIME"
        );
        let now = crate::now_ms();
        let expires = now
            .checked_add(ttl)
            .ok_or_else(|| anyhow::anyhow!("retention overflow"))?;
        // Reserve the ID durably before creating its file. A crash can then be retried
        // under the same ID and original expiry, even if the file already exists.
        self.db.execute(
            "INSERT INTO ingestion(id,mailbox_id,message_id,created_at,expires_at,status)
             VALUES(?,?,?,strftime('%Y-%m-%dT%H:%M:%fZ','now'),?,'pending')
             ON CONFLICT(mailbox_id,message_id) DO NOTHING",
            params![Uuid::new_v4().to_string(), mail, msg, expires],
        )?;
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (id, expired): (String, bool) = tx.query_row(
            "SELECT id, expires_at<=? OR status='expired' FROM ingestion
             WHERE mailbox_id=? AND message_id=?",
            params![crate::now_ms(), mail, msg],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let file = self.dir.join(format!("{id}.eml"));
        if expired {
            remove_original(&file)?;
            tx.execute("UPDATE ingestion SET status='expired' WHERE id=?", [&id])?;
        } else {
            if !file.exists() {
                let pending = file.with_extension("eml.tmp");
                if pending.exists() {
                    fs::remove_file(&pending)?;
                }
                let mut tmp = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&pending)?;
                tmp.write_all(bytes)?;
                tmp.sync_all()?;
                fs::rename(pending, file)?;
            }
            tx.execute("UPDATE ingestion SET status='stored' WHERE id=?", [&id])?;
        }
        tx.commit()?;
        Ok((id, expired))
    }
    pub fn read(&mut self, id: &str) -> Result<Vec<u8>> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            tx.query_row(
                "SELECT 1 FROM ingestion WHERE id=? AND status='stored' AND expires_at>?",
                params![id, crate::now_ms()],
                |_| Ok(())
            )
            .optional()?
            .is_some(),
            OriginalUnavailable
        );
        let mime = fs::read(self.dir.join(format!("{id}.eml")))?;
        tx.commit()?;
        Ok(mime)
    }
    pub fn recent(dir: &Path) -> Result<()> {
        ensure!(dir.is_absolute(), "storage directory must be absolute");
        check_private(dir)?;
        let db = Connection::open_with_flags(
            dir.join("ingestion.sqlite"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        db.busy_timeout(Duration::from_secs(5))?;
        let has_date: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('ingestion') WHERE name='created_at')",
            [],
            |r| r.get(0),
        )?;
        let sql = if has_date {
            "SELECT id,created_at,status FROM ingestion ORDER BY created_at DESC,rowid DESC LIMIT 20"
        } else {
            "SELECT id,NULL,status FROM ingestion ORDER BY rowid DESC LIMIT 20"
        };
        let mut stmt = db.prepare(sql)?;
        let mut rows = stmt.query([])?;
        println!("id  created_at  status");
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let date: Option<String> = row.get(1)?;
            let status: String = row.get(2)?;
            println!("{id}  {}  {status}", date.as_deref().unwrap_or("unknown"));
        }
        Ok(())
    }
    pub fn purge(&mut self) -> Result<usize> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut stmt =
            tx.prepare("SELECT id FROM ingestion WHERE expires_at<=? AND status!='expired'")?;
        let ids = stmt
            .query_map([crate::now_ms()], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        for id in &ids {
            remove_original(&self.dir.join(format!("{id}.eml")))?;
            tx.execute("UPDATE ingestion SET status='expired' WHERE id=?", [id])?;
        }
        tx.commit()?;
        Ok(ids.len())
    }
}
fn remove_original(file: &Path) -> Result<()> {
    for path in [file.to_path_buf(), file.with_extension("eml.tmp")] {
        match fs::remove_file(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            other => other?,
        }
    }
    Ok(())
}
