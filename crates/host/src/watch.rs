use crate::{gmail, now_ms, open_store, processor, retention, setting, store::Store};
use anyhow::{bail, ensure, Context, Result};
use rusqlite::params;
use serde_json::Value;
use std::{
    env, fs,
    io::Read,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

fn checkpoint(store: &Store, mail: &str, key: &str, now: i64) -> Result<i64> {
    store.db.execute(
        "INSERT OR IGNORE INTO watch_checkpoint VALUES(?,?,?)",
        params![mail, key, now - 1],
    )?;
    Ok(store.db.query_row(
        "SELECT after_second FROM watch_checkpoint WHERE mailbox=? AND subjects=?",
        params![mail, key],
        |r| r.get(0),
    )?)
}
pub const NO_RESULT: u8 = 3;

fn process_child(id: &str, qemu: &str) -> Result<Value> {
    let mut cmd = Command::new(env::current_exe()?);
    cmd.args(["watch-process", id, qemu]).env_clear();
    for k in [
        "PATH",
        "RAW_STORE_DIR",
        "REVIEW_QUEUE_DIR",
        "SAFE_EMAIL_MODEL",
        "OLLAMA_URL",
    ] {
        if let Some(v) = env::var_os(k) {
            cmd.env(k, v);
        }
    }
    use wait_timeout::ChildExt;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let Some(status) = child.wait_timeout(Duration::from_secs(110))? else {
        let _ = child.kill();
        child.wait()?;
        bail!("processor timed out for ingestion {id}");
    };
    match status.code() {
        Some(0 | 1) => (),
        Some(2) => return Err(std::io::Error::other("processor setup or storage failed").into()),
        Some(code) if code == i32::from(NO_RESULT) => bail!("worker_no_result"),
        _ => bail!("processor terminated for ingestion {id}"),
    }
    let mut output = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(1025)
        .read_to_end(&mut output)?;
    ensure!(output.len() <= 1024, "processor output exceeds limit");
    Ok(serde_json::from_slice(&output)?)
}
fn process_message(id: &str, process: &mut impl FnMut(&str) -> Result<Value>) -> Result<()> {
    let row = process(id)?;
    ensure!(row["ingestionId"] == id, "ingestion ID mismatch");
    match row["status"].as_str() {
        Some("review") if row["classification"] != "other" => println!("Queued for Notion: {id}"),
        Some("review") => (),
        Some("quarantine") => println!(
            "Ingestion {id}: quarantined ({})",
            row["reason"].as_str().unwrap_or("invalid frame")
        ),
        _ => bail!("invalid processor output"),
    }
    Ok(())
}

fn process_with_retry(
    id: &str,
    stop: &AtomicBool,
    process: &mut impl FnMut(&str) -> Result<Value>,
) -> Result<bool> {
    for attempt in 1..=2 {
        if stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        match process_message(id, process) {
            Ok(()) => return Ok(true),
            Err(err) if err.is::<std::io::Error>() => return Err(err),
            Err(_) if attempt == 1 => eprintln!("Retrying processor for ingestion {id}"),
            Err(err) => eprintln!("Ingestion {id}: held after two processor failures ({err})"),
        }
    }
    Ok(false)
}

fn hold(store: &Store, mail: &str, msg: &str, stage: &str) -> Result<()> {
    store.db.execute(
        "INSERT OR IGNORE INTO watch_held VALUES(?,?,?)",
        params![mail, msg, stage],
    )?;
    Ok(())
}

pub fn run(qemu: &str) -> Result<()> {
    processor::executable(qemu)?;
    for artifact in ["target/guest/kernel", "target/guest/initramfs.gz"] {
        fs::File::open(artifact)
            .with_context(|| format!("build missing guest artifact {artifact}"))?;
    }
    let mut gmail = gmail::Gmail::new()?;
    let config = Filter::new(
        setting("GMAIL_MAILBOX_ID")?,
        retention()?,
        gmail::subjects(&env::var("GMAIL_WATCH_SUBJECTS").unwrap_or_default())?,
    );
    let mut store = open_store()?;
    let stop = Arc::new(AtomicBool::new(false));
    for sig in [signal_hook::consts::SIGTERM, signal_hook::consts::SIGINT] {
        signal_hook::flag::register(sig, stop.clone())?;
    }
    println!(
        "Watching for new inbox messages with subject matching {}.",
        config.subjects.join(", ")
    );
    while !stop.load(Ordering::Relaxed) {
        config.poll(&mut store, &mut gmail, &stop, now_ms() / 1000, |id| {
            process_child(id, qemu)
        })?;
        for _ in 0..150 {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}

struct Filter {
    mailbox: String,
    retention: i64,
    subjects: Vec<String>,
    key: String,
}

impl Filter {
    fn new(mailbox: String, retention: i64, subjects: Vec<String>) -> Self {
        let mut sorted = subjects.clone();
        sorted.sort();
        let key = serde_json::to_string(&sorted).expect("serializing subject strings");
        Self {
            mailbox,
            retention,
            subjects,
            key,
        }
    }

    fn poll(
        &self,
        store: &mut Store,
        gmail: &mut gmail::Gmail,
        stop: &AtomicBool,
        start: i64,
        mut process: impl FnMut(&str) -> Result<Value>,
    ) -> Result<()> {
        store.purge()?;
        let mail = &self.mailbox;
        let after = checkpoint(store, mail, &self.key, start)?;
        for msg in gmail.list(&self.subjects, after)? {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            let done = store.db.query_row(
                "SELECT EXISTS(SELECT 1 FROM watch_complete WHERE mailbox=?1 AND message_id=?2
                 UNION ALL SELECT 1 FROM watch_held WHERE mailbox=?1 AND message_id=?2)",
                params![mail, msg],
                |r| r.get::<_, bool>(0),
            )?;
            if done {
                continue;
            }
            let raw = match gmail.raw(&msg) {
                Ok(raw) => raw,
                Err(err) if err.is::<gmail::InvalidRaw>() => {
                    hold(store, mail, &msg, "fetch")?;
                    eprintln!("Gmail message {msg}: held ({err})");
                    continue;
                }
                Err(err) => return Err(err),
            };
            if let Some(raw) = raw {
                let (id, expired) = store.store(mail, &msg, &raw, self.retention)?;
                if expired {
                    println!("Ingestion {id}: expired");
                } else if !process_with_retry(&id, stop, &mut process)? {
                    if stop.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    hold(store, mail, &msg, "process")?;
                    continue;
                }
            }
            store.db.execute(
                "INSERT OR IGNORE INTO watch_complete VALUES(?,?)",
                params![mail, msg],
            )?;
        }
        if stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        store.db.execute("UPDATE watch_checkpoint SET after_second=max(after_second,?) WHERE mailbox=? AND subjects=?",params![start-60,mail,self.key])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn poll_preserves_checkpoint_on_gmail_authorization_failure() {
        let temp = tempfile::tempdir().unwrap();
        let mut store = Store::open(temp.path().join("raw")).unwrap();
        let config = Filter::new("test".into(), 60000, vec!["invoice".into()]);
        let (url, requests) = crate::tests::server(vec![
            (200, json!({"messages":[{"id":"first"}]})),
            (401, json!({})),
        ]);
        let mut gmail = gmail::Gmail::simulation(&url);
        let err = config
            .poll(&mut store, &mut gmail, &AtomicBool::new(false), 500, |_| {
                unreachable!("unauthorized fetch reached processor")
            })
            .unwrap_err();
        assert_eq!(err.to_string(), "Gmail fetch failed (HTTP 401)");
        assert_eq!(checkpoint(&store, "test", &config.key, 600).unwrap(), 499);
        let held: u32 = store
            .db
            .query_row("SELECT count(*) FROM watch_held", [], |r| r.get(0))
            .unwrap();
        assert_eq!(held, 0);
        requests.join().unwrap();
    }

    #[test]
    fn poll_holds_failures_purges_originals_and_advances_checkpoint() {
        let temp = tempfile::tempdir().unwrap();
        let raw = temp.path().join("raw");
        let config = Filter::new("test".into(), 60000, vec!["invoice".into()]);
        let stop = AtomicBool::new(false);
        let page = json!({"messages":[{"id":"badraw"},{"id":"badworker"},{"id":"good"}]});
        let body = |id: &str| json!({"id":id,"raw":"aGk"});
        let (url, requests) = crate::tests::server(vec![
            (200, page.clone()),
            (200, json!({"id":"badraw","raw":"!"})),
            (200, body("badworker")),
            (200, body("good")),
            (200, page),
        ]);
        let mut gmail = gmail::Gmail::simulation(&url);
        let mut store = Store::open(raw.clone()).unwrap();
        let (expired, _) = store.store("test", "expired", b"old", 60000).unwrap();
        store
            .db
            .execute("UPDATE ingestion SET expires_at=1 WHERE id=?", [&expired])
            .unwrap();
        let mut attempts = 0;
        config
            .poll(&mut store, &mut gmail, &stop, 100, |id| {
                attempts += 1;
                if attempts <= 2 {
                    bail!("simulated worker failure");
                }
                Ok(json!({"status":"review","classification":"invoice","ingestionId":id}))
            })
            .unwrap();
        assert_eq!(attempts, 3);
        assert!(!raw.join(format!("{expired}.eml")).exists());
        for (msg, expected) in [("badraw", "fetch"), ("badworker", "process")] {
            let stage: String = store
                .db
                .query_row(
                    "SELECT stage FROM watch_held WHERE mailbox='test' AND message_id=?",
                    [msg],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(stage, expected);
        }
        let mut store = Store::open(raw).unwrap();
        config
            .poll(&mut store, &mut gmail, &stop, 500, |_| {
                unreachable!("held or completed message replayed")
            })
            .unwrap();
        assert_eq!(checkpoint(&store, "test", &config.key, 500).unwrap(), 440);
        assert_eq!(requests.join().unwrap().len(), 5);
    }

    #[test]
    fn resumed_scan_queues_downtime_mail_once_and_retries_unfinished_messages() {
        let temp = tempfile::tempdir().unwrap();
        let raw = temp.path().join("raw");
        let queue = temp.path().join("queue");
        let config = Filter::new("test".into(), 60000, vec!["invoice".into()]);
        let stop = AtomicBool::new(false);
        let page = json!({"messages":[{"id":"first"},{"id":"second"}]});
        let body = |id: &str| json!({"id":id,"raw":"aGk"});
        let (url, requests) = crate::tests::server(vec![
            (200, json!({})),
            (200, page.clone()),
            (200, body("first")),
            (200, body("second")),
            (200, page.clone()),
            (200, body("second")),
            (200, page),
        ]);
        let mut gmail = gmail::Gmail::simulation(&url);
        let open = || Store::open(raw.clone()).unwrap();
        config
            .poll(&mut open(), &mut gmail, &stop, 100, |_| unreachable!())
            .unwrap();
        let enqueue = |id: &str| {
            let row = json!({"status":"review","classification":"invoice","ingestionId":id,"candidate":{"supplier":"V01","currency":"USD","minorUnits":"1200"}});
            crate::queue::save(&queue, id, &row)?;
            Ok(row)
        };
        let mut n = 0;
        let failed = config.poll(&mut open(), &mut gmail, &stop, 500, |id| {
            n += 1;
            if n > 1 {
                stop.store(true, Ordering::Relaxed);
                bail!("simulated interrupted processor")
            }
            enqueue(id)
        });
        assert!(failed.is_ok());
        stop.store(false, Ordering::Relaxed);
        config
            .poll(&mut open(), &mut gmail, &stop, 700, enqueue)
            .unwrap();
        config
            .poll(&mut open(), &mut gmail, &stop, 730, |_| {
                unreachable!("completed message replayed")
            })
            .unwrap();
        assert_eq!(fs::read_dir(queue).unwrap().count(), 2);
        let r = requests.join().unwrap();
        for i in [0, 1, 4] {
            assert!(r[i].0.contains("after%3A99"));
        }
        assert!(r[6].0.contains("after%3A640"));
    }
}
