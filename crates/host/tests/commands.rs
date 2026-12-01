use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output, Stdio},
};
use tempfile::tempdir;
const BIN: &str = env!("CARGO_BIN_EXE_safe-email");

fn executable(path: &Path, script: &str) {
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}
fn extract(worker: &Path, mime: &[u8]) -> Output {
    let mut child = Command::new(BIN)
        .args(["extract", worker.to_str().unwrap()])
        .env_clear()
        .env("GMAIL_ACCESS_TOKEN", "synthetic")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(mime).unwrap();
    child.wait_with_output().unwrap()
}
#[test]
fn frame_validation_quarantine_and_worker_errors_have_distinct_exits() {
    let temp = tempdir().unwrap();
    let worker = temp.path().join("emulator");
    for (frame, code, expected) in [
        (
            "v1|V02|KRW|18446744073709551615",
            0,
            json!({"status":"review","classification":"invoice","candidate":{"supplier":"V02","currency":"KRW","minorUnits":"18446744073709551615"}}),
        ),
        (
            "v1|V01|USD|0",
            0,
            json!({"status":"review","classification":"unsure","candidate":{"supplier":"V01","currency":"USD","minorUnits":"0"}}),
        ),
        ("v1|V01|USD|1|extra", 1, json!({"status":"quarantine"})),
        (
            "QUARANTINE unsupported_part",
            1,
            json!({"status":"quarantine","reason":"unsupported_part"}),
        ),
        (
            "QUARANTINE private diagnostic",
            1,
            json!({"status":"quarantine"}),
        ),
    ] {
        executable(
            &worker,
            &format!("#!/bin/sh\ntest -z \"$GMAIL_ACCESS_TOKEN\" || exit 2\nprintf '%s' '{frame}'"),
        );
        let result = extract(&worker, b"synthetic");
        assert_eq!(result.status.code(), Some(code));
        assert_eq!(
            serde_json::from_slice::<Value>(&result.stdout).unwrap(),
            expected
        );
    }
    executable(&worker, "#!/bin/sh\nexit 9");
    assert_eq!(extract(&worker, b"test").status.code(), Some(2));
    assert_eq!(extract(&worker, b"").status.code(), Some(1));
}
#[test]
fn process_replays_an_existing_ingestion_into_one_queue_file() {
    let temp = tempdir().unwrap();
    let dir = temp.path().join("raw");
    let queue = temp.path().join("queue");
    assert!(Command::new(BIN)
        .arg("purge")
        .env("RAW_STORE_DIR", &dir)
        .output()
        .unwrap()
        .status
        .success());
    let id = "c62f9be0-0a36-4172-af61-8f88ac000000";
    let db = Connection::open(dir.join("ingestion.sqlite")).unwrap();
    db.execute("INSERT INTO ingestion(id,mailbox_id,message_id,status,expires_at) VALUES(?,'mail','old','stored',?)",params![id,i64::MAX]).unwrap();
    fs::write(dir.join(format!("{id}.eml")), b"synthetic").unwrap();
    let worker = temp.path().join("worker");
    executable(&worker, "#!/bin/sh\nprintf 'v1|V01|USD|001200'");
    for _ in 0..2 {
        let out = Command::new(BIN)
            .args(["process", id, worker.to_str().unwrap()])
            .env_clear()
            .env("REVIEW_QUEUE_DIR", &queue)
            .env("RAW_STORE_DIR", &dir)
            .output()
            .unwrap();
        assert!(out.status.success());
        let row: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(row["candidate"]["minorUnits"], "1200");
        assert_eq!(row["ingestionId"], id);
        assert_eq!(
            row,
            serde_json::from_slice::<Value>(&fs::read(queue.join(id)).unwrap()).unwrap()
        );
        executable(&worker, "#!/bin/sh\nexit 9");
    }
    assert_eq!(fs::read_dir(queue).unwrap().count(), 1);
}
#[test]
fn writer_requires_a_configured_destination() {
    let out = Command::new(BIN)
        .args(["writer", "c62f9be0-0a36-4172-af61-8f88ac000000"])
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8(out.stderr)
        .unwrap()
        .contains("NOTION_DATA_SOURCE_ID"));
}

#[test]
fn ambiguous_classifier_receives_only_gate_fields_and_has_closed_output() {
    let temp = tempdir().unwrap();
    let worker = temp.path().join("worker");
    executable(&worker, "#!/bin/sh\nprintf 'v1|V02|USD|0'");
    for (reply, expected) in [("\"other\"", "other"), ("\"arbitrary\"", "unsure")] {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.server_addr());
        let thread = std::thread::spawn(move || {
            let mut req = server
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            assert_eq!(req.url(), "/api/generate");
            let body: Value = serde_json::from_reader(req.as_reader()).unwrap();
            assert!(body.get("tools").is_none());
            assert_eq!(
                serde_json::from_str::<Value>(body["prompt"].as_str().unwrap()).unwrap(),
                json!({"supplier":"V02","currency":"USD","minorUnits":"0"})
            );
            req.respond(tiny_http::Response::from_string(
                json!({"response":reply}).to_string(),
            ))
            .unwrap();
        });
        let mut child = Command::new(BIN)
            .args(["extract", worker.to_str().unwrap()])
            .env_clear()
            .env("OLLAMA_URL", url)
            .env("SAFE_EMAIL_MODEL", "synthetic")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"private raw email")
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        assert_eq!(
            serde_json::from_slice::<Value>(&out.stdout).unwrap()["classification"],
            expected
        );
        thread.join().unwrap();
    }
}

#[test]
fn emulator_lookup_skips_non_executable_files_on_path() {
    let tmp = tempdir().unwrap();
    let first = tmp.path().join("first");
    let second = tmp.path().join("second");
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    fs::write(first.join("qemu-system-x86_64"), b"placeholder").unwrap();
    executable(
        &second.join("qemu-system-x86_64"),
        "#!/bin/sh\nprintf 'v1|V01|USD|1200'",
    );
    let mut child = Command::new(BIN)
        .arg("extract")
        .env_clear()
        .env("PATH", std::env::join_paths([first, second]).unwrap())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"synthetic").unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["status"],
        "review"
    );
}

#[test]
fn recent_does_not_create_or_migrate_a_database() {
    let tmp = tempdir().unwrap();
    fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let recent = || {
        Command::new(BIN)
            .arg("recent")
            .env_clear()
            .env("RAW_STORE_DIR", tmp.path())
            .output()
            .unwrap()
    };
    assert!(!recent().status.success());
    let path = tmp.path().join("ingestion.sqlite");
    assert!(!path.exists());
    let db = Connection::open(&path).unwrap();
    db.execute_batch("CREATE TABLE ingestion(id TEXT,status TEXT); INSERT INTO ingestion VALUES ('legacy','stored');").unwrap();
    let before = fs::read(&path).unwrap();
    let out = recent();
    assert!(out.status.success());
    assert!(String::from_utf8(out.stdout)
        .unwrap()
        .contains("legacy  unknown  stored"));
    assert_eq!(fs::read(&path).unwrap(), before);
}
