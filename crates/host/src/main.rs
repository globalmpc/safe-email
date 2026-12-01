mod gmail;
mod processor;
mod queue;
mod store;
mod watch;
mod writer;

use anyhow::{anyhow, bail, ensure, Context, Result};
use reqwest::blocking::{Client, Response};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Read},
    path::PathBuf,
    process::ExitCode,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use store::Store;

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("system clock")
        .as_millis() as i64
}
fn setting(name: &str) -> Result<String> {
    env::var(name)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("set {name}"))
}
fn client(seconds: u64) -> Result<Client> {
    Ok(Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(seconds))
        .build()?)
}
fn bounded_json(res: Response, limit: u64) -> Result<Value> {
    let mut buf = vec![];
    res.take(limit + 1).read_to_end(&mut buf)?;
    ensure!(buf.len() as u64 <= limit, "response exceeds limit");
    serde_json::from_slice(&buf).map_err(|_| anyhow!("invalid JSON response"))
}
fn queue_dir() -> PathBuf {
    env::var_os("REVIEW_QUEUE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            env::var_os("RAW_STORE_DIR")
                .map(|p| PathBuf::from(p).join("review"))
                .unwrap_or_else(|| "/review".into())
        })
}
fn retention() -> Result<i64> {
    setting("RAW_RETENTION_SECONDS")?
        .parse::<i64>()?
        .checked_mul(1000)
        .filter(|n| *n > 0)
        .context("invalid retention")
}
fn open_store() -> Result<Store> {
    Store::open(setting("RAW_STORE_DIR")?.into())
}
fn demo(qemu: &str) -> Result<()> {
    let invoice = processor::extract(&fs::read("/fixtures/invoice.eml")?, qemu)?;
    ensure!(
        invoice
            == json!({"status":"review","candidate":{"supplier":"V01","currency":"USD","minorUnits":"1200"},"classification":"invoice"}),
        "unexpected invoice result"
    );
    println!("Invoice PDF    Ready for verification   V01 / USD / 1200 minor units");
    let zip = processor::extract(&fs::read("/fixtures/encrypted.eml")?, qemu)?;
    ensure!(
        zip == json!({"status":"quarantine","reason":"unsupported_part"}),
        "unexpected ZIP result"
    );
    println!("Encrypted ZIP  Quarantined              unsupported_part");
    Ok(())
}
fn uses_setting(command: &str, key: &str) -> bool {
    match key {
        "GMAIL_CLIENT_ID"
        | "GMAIL_CLIENT_SECRET"
        | "GMAIL_REFRESH_TOKEN"
        | "GMAIL_ACCESS_TOKEN" => matches!(command, "watch" | "smoke" | "ingest"),
        "GMAIL_MAILBOX_ID" | "RAW_RETENTION_SECONDS" => matches!(command, "watch" | "ingest"),
        "GMAIL_WATCH_SUBJECTS" => command == "watch",
        "RAW_STORE_DIR" => matches!(
            command,
            "watch" | "ingest" | "process" | "recent" | "purge" | "writer"
        ),
        "REVIEW_QUEUE_DIR" => matches!(command, "watch" | "process" | "writer"),
        "SAFE_EMAIL_MODEL" | "OLLAMA_URL" => {
            matches!(command, "watch" | "process" | "extract" | "demo")
        }
        "NOTION_TOKEN" | "NOTION_DATA_SOURCE_ID" => command == "writer",
        _ => false,
    }
}

fn run() -> Result<u8> {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|s| s == "--env-file") {
        ensure!(args.len() >= 3, "expected --env-file FILE COMMAND");
        let file_error = |_| anyhow!("could not load environment file");
        for entry in dotenvy::from_path_iter(&args[1]).map_err(file_error)? {
            let (key, value) = entry.map_err(file_error)?;
            if uses_setting(&args[2], &key) && env::var_os(&key).is_none() {
                env::set_var(key, value);
            }
        }
        args.drain(..2);
    }
    let (cmd, rest) = args.split_first().context("expected a command")?;
    let qemu = rest
        .last()
        .map(String::as_str)
        .unwrap_or("qemu-system-x86_64");
    match (cmd.as_str(), rest) {
        ("watch", [] | [_]) => watch::run(qemu)?,
        ("demo", [] | [_]) => demo(qemu)?,
        ("writer", []) => writer::run(None, false)?,
        ("writer", [flag, id]) if flag == "--release" => writer::run(Some(id), true)?,
        ("writer", [id]) => writer::run(Some(id), false)?,
        ("purge", []) => println!("Purged {} expired originals", open_store()?.purge()?),
        ("recent", []) => Store::recent(std::path::Path::new(&setting("RAW_STORE_DIR")?))?,
        ("smoke" | "ingest", [message]) => {
            let bytes = gmail::Gmail::new()?.raw(message)?.context("Gmail message is missing")?;
            if cmd == "smoke" {
                println!("Fetched {} bytes of raw MIME", bytes.len());
            } else {
                let (id, expired) = open_store()?.store(
                    &setting("GMAIL_MAILBOX_ID")?, message, &bytes, retention()?
                )?;
                let status = if expired { "expired" } else { "stored" };
                println!("Ingestion {id}: {status}");
            }
        }
        ("extract", [] | [_]) => {
            let mut raw = Vec::new();
            io::stdin().take(processor::MAX as u64 + 1).read_to_end(&mut raw)?;
            return emit(processor::extract(&raw, qemu)?);
        }
        ("process" | "watch-process", [id] | [id, _]) => {
            ensure!(uuid::Uuid::parse_str(id)?.to_string() == *id, "invalid ingestion ID");
            let raw = match open_store()?.read(id) {
                Err(err) if cmd == "watch-process" && err.is::<store::OriginalUnavailable>() => {
                    return emit(json!({"status":"quarantine","ingestionId":id,"reason":"original_unavailable"}));
                }
                result => result?,
            };
            let queue = queue_dir();
            match queue::read(&queue, id) {
                Ok(row) => {
                    return emit(queue::validated_candidate(id, &row)?);
                }
                Err(err) if err.downcast_ref::<io::Error>()
                    .is_some_and(|err| err.kind() == io::ErrorKind::NotFound) => (),
                Err(err) => return Err(err),
            }
            let emulator = rest.get(1).map(String::as_str).unwrap_or("qemu-system-x86_64");
            let mut row = match processor::extract(&raw, emulator) {
                Err(err) if cmd == "watch-process" && err.is::<processor::WorkerNoResult>() => {
                    return Ok(watch::NO_RESULT);
                }
                result => result?,
            };
            row["ingestionId"] = json!(id);
            if row["status"] == "review" && row["classification"] != "other" {
                row = queue::save(&queue, id, &row)?;
            }
            return emit(row);
        }
        _ => bail!("usage: safe-email [--env-file FILE] watch [QEMU] | smoke MESSAGE | ingest MESSAGE | process ID [QEMU] | extract [QEMU] | purge | recent | writer [ID | --release ID] | demo"),
    }
    Ok(0)
}
fn emit(row: Value) -> Result<u8> {
    println!("{row}");
    Ok(u8::from(row["status"] == "quarantine"))
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => code.into(),
        Err(err) => {
            eprintln!("{err}");
            2.into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_http::{Response as Reply, Server, StatusCode};
    pub fn server(
        replies: Vec<(u16, Value)>,
    ) -> (String, std::thread::JoinHandle<Vec<(String, String)>>) {
        let server = Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.server_addr());
        let handle = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for (code, body) in replies {
                let mut r = server
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap()
                    .expect("missing request");
                let mut data = String::new();
                r.as_reader().read_to_string(&mut data).unwrap();
                requests.push((r.url().to_string(), data));
                r.respond(Reply::from_string(body.to_string()).with_status_code(StatusCode(code)))
                    .unwrap();
            }
            requests
        });
        (url, handle)
    }
    #[test]
    fn legacy_store_migrates_and_restarts_without_replaying_completed_mail() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("raw");
        store::private(&path).unwrap();
        let db = rusqlite::Connection::open(path.join("ingestion.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE ingestion(id TEXT PRIMARY KEY, mailbox_id TEXT,message_id TEXT,expires_at INTEGER,status TEXT, UNIQUE(mailbox_id,message_id));INSERT INTO ingestion VALUES('old','m','old',1,'expired')").unwrap();
        drop(db);
        let mut store = Store::open(path.clone()).unwrap();
        let (id, _) = store.store("mail", "message", b"original", 10000).unwrap();

        store
            .db
            .execute("INSERT INTO watch_complete VALUES('mail','message')", [])
            .unwrap();
        drop(store);
        let mut store = Store::open(path).unwrap();

        assert_eq!(
            store
                .db
                .query_row("SELECT count(*) FROM watch_complete", [], |r| r
                    .get::<_, u32>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            store
                .store("mail", "message", b"different", 20000)
                .unwrap()
                .0,
            id
        );
        assert_eq!(store.read(&id).unwrap(), b"original");
        assert!(store
            .db
            .query_row("SELECT created_at FROM ingestion WHERE id='old'", [], |r| r
                .get::<_, Option<String>>(0))
            .unwrap()
            .is_none());
        store
            .db
            .execute("UPDATE ingestion SET expires_at=1 WHERE id=?", [&id])
            .unwrap();
        assert!(store.read(&id).is_err());
        assert_eq!(store.purge().unwrap(), 1);
        assert!(store.store("mail", "message", b"again", 10000).unwrap().1);
        assert!(!store.dir.join(format!("{id}.eml")).exists());
    }
    #[test]
    fn legacy_queue_reuses_equivalent_json_and_rejects_conflicts() {
        let tmp = tempfile::tempdir().unwrap();
        let queue = tmp.path().join("review");
        store::private(&queue).unwrap();
        fs::write(
            queue.join("test"),
            r#"{"status":"review","candidate":{"currency":"USD"}}"#,
        )
        .unwrap();
        queue::save(
            &queue,
            "test",
            &json!({"candidate":{"currency":"USD"},"status":"review"}),
        )
        .unwrap();
        assert!(queue::save(&queue, "test", &json!({"status":"quarantine"})).is_err());
    }
    #[test]
    fn insufficiently_private_storage_rejected() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Store::open(tmp.path().into()).is_err());
    }
    #[test]
    fn example_secrets_are_empty() {
        let source = include_str!("../../../.env.example");
        for line in source.lines().filter(|s| !s.starts_with('#')) {
            if let Some((key, value)) = line.split_once('=') {
                if ["TOKEN", "SECRET", "CLIENT_ID"]
                    .iter()
                    .any(|end| key.ends_with(end))
                {
                    assert!(value.is_empty(), "clear {key} in template")
                }
            }
        }
    }

    #[test]
    fn credentials_are_scoped_to_commands() {
        for key in [
            "GMAIL_ACCESS_TOKEN",
            "GMAIL_REFRESH_TOKEN",
            "GMAIL_CLIENT_SECRET",
        ] {
            assert!(uses_setting("watch", key));
            assert!(!uses_setting("writer", key));
            assert!(!uses_setting("process", key));
        }
        assert!(uses_setting("writer", "NOTION_TOKEN"));
        assert!(!uses_setting("watch", "NOTION_TOKEN"));
    }
}
