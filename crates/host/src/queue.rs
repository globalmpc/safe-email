use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    fs::OpenOptions,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
use tempfile::NamedTempFile;

/// Open the published record once and enforce the same limits for review and replay.
pub fn read(dir: &Path, id: &str) -> Result<Value> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join(id))?;
    ensure!(file.metadata()?.is_file(), "invalid queue record");
    let mut bytes = Vec::new();
    file.take(1025).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 1024, "invalid queue record");
    Ok(serde_json::from_slice(&bytes)?)
}

pub fn validated_candidate(id: &str, row: &Value) -> Result<Value> {
    let cand = &row["candidate"];
    let field = |k: &str| cand[k].as_str().context("invalid candidate fields");
    let (supplier, currency, minor) =
        (field("supplier")?, field("currency")?, field("minorUnits")?);
    let frame = format!("v1|{supplier}|{currency}|{minor}");
    let valid = safe_email_gate::validate(frame.as_bytes()).context("invalid queued candidate")?;
    ensure!(
        valid.minor.to_string() == minor
            && row["ingestionId"] == id
            && row["status"] == "review"
            && matches!(row["classification"].as_str(), Some("invoice" | "unsure")),
        "invalid queued candidate"
    );
    Ok(json!({
        "ingestionId": id,
        "status": "review",
        "classification": row["classification"],
        "candidate": {"supplier": supplier, "currency": currency, "minorUnits": minor}
    }))
}

pub fn save(dir: &Path, id: &str, record: &Value) -> Result<Value> {
    crate::store::private(dir)?;
    let mut tmp = NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, record)?;
    tmp.flush()?;
    tmp.as_file().sync_all()?;
    match tmp.persist_noclobber(dir.join(id)) {
        Ok(_) => Ok(record.clone()),
        Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => {
            let existing = read(dir, id)?;
            let mut normalized = existing.clone();
            if let Some(classification) = normalized.get_mut("classification") {
                *classification = record["classification"].clone();
            }
            ensure!(normalized == *record, "queued candidate differs");
            Ok(existing)
        }
        Err(e) => Err(e.error.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, os::unix::fs::symlink};
    #[test]
    fn replay_preserves_the_first_classification_and_rejects_candidate_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("queue");
        let mut row = json!({"classification":"unsure","candidate":{"minorUnits":"0"}});
        let original = save(&dir, "test", &row).unwrap();
        row["classification"] = json!("invoice");
        assert_eq!(save(&dir, "test", &row).unwrap(), original);
        assert_eq!(read(&dir, "test").unwrap(), original);
        row["candidate"]["minorUnits"] = json!("1");
        assert!(save(&dir, "test", &row).is_err());
    }

    #[test]
    fn replay_requires_a_regular_bounded_queue_record() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("queue");
        crate::store::private(&dir).unwrap();
        let row = json!({"status":"review"});
        let other = tmp.path().join("other");
        fs::write(&other, row.to_string()).unwrap();
        symlink(&other, dir.join("link")).unwrap();
        fs::write(dir.join("oversize"), vec![b' '; 1025]).unwrap();
        for id in ["link", "oversize"] {
            assert!(read(&dir, id).is_err());
            assert!(save(&dir, id, &row).is_err());
        }
    }
}
