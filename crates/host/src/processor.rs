use anyhow::{ensure, Context, Result};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use tempfile::tempdir;
use wait_timeout::ChildExt;

#[derive(Debug)]
pub struct WorkerNoResult;

impl std::fmt::Display for WorkerNoResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("worker_no_result")
    }
}

impl std::error::Error for WorkerNoResult {}

pub const MAX: usize = 8 * 1024 * 1024;
pub fn executable(qemu: &str) -> Result<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let runnable = |path: &Path| {
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    let requested = Path::new(qemu);
    if qemu.contains('/') {
        ensure!(
            runnable(requested),
            "QEMU path must name an executable file"
        );
        return Ok(requested.to_path_buf());
    }
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join(qemu))
        .find(|path| runnable(path))
        .context("QEMU executable was not found on PATH")
}

pub fn extract(raw: &[u8], qemu: &str) -> Result<Value> {
    extract_with_timeout(raw, qemu, Duration::from_secs(90))
}

fn extract_with_timeout(raw: &[u8], qemu: &str, timeout: Duration) -> Result<Value> {
    if raw.is_empty() || raw.len() > MAX {
        return Ok(json!({"status":"quarantine"}));
    }
    let dir = tempdir()?;
    let path = dir.path().join("message.raw");
    let mut disk = fs::File::create(&path)?;
    disk.write_all(&(raw.len() as u32).to_be_bytes())?;
    disk.write_all(raw)?;
    disk.set_len(((raw.len() + 4).div_ceil(512) * 512) as u64)?;
    drop(disk);
    let emulator = executable(qemu)?;
    let mut child = Command::new(emulator)
        .env_clear()
        .args([
            "-nodefaults",
            "-display",
            "none",
            "-monitor",
            "none",
            "-serial",
            "stdio",
            "-nic",
            "none",
            "-no-reboot",
            "-m",
            "768",
            "-smp",
            "1",
            "-kernel",
            "target/guest/kernel",
            "-initrd",
            "target/guest/initramfs.gz",
            "-append",
            "rdinit=/init console=tty0 quiet loglevel=0 panic=1",
            "-drive",
            &format!(
                "file={},if=virtio,format=raw,readonly=on",
                path.display().to_string().replace(',', ",,")
            ),
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("start offline worker")?;
    // Pipes have bounded kernel buffers; excessive output blocks the worker until its deadline.
    let Some(status) = child.wait_timeout(timeout)? else {
        let _ = child.kill();
        child.wait()?;
        return Ok(json!({"status":"quarantine","reason":"resource_limit"}));
    };
    ensure!(status.success(), WorkerNoResult);
    let mut frame = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .take(257)
        .read_to_end(&mut frame)?;
    ensure!(
        !frame.is_empty()
            && frame.len() <= 256
            && std::io::copy(
                &mut child.stderr.take().unwrap().take(257),
                &mut std::io::sink()
            )? <= 256,
        WorkerNoResult
    );
    if let Some(c) = safe_email_gate::validate(&frame) {
        let candidate =
            json!({"supplier":c.supplier,"currency":c.currency,"minorUnits":c.minor.to_string()});
        let class = if c.minor > 0 {
            "invoice"
        } else {
            classify(&candidate).unwrap_or("unsure")
        };
        return Ok(json!({"status":"review","candidate":candidate,"classification":class}));
    }
    let mut result = json!({"status":"quarantine"});
    if let Some(reason) = frame
        .strip_prefix(b"QUARANTINE ")
        .and_then(|v| std::str::from_utf8(v).ok())
    {
        if matches!(
            reason,
            "conflicting_fields"
                | "encrypted_pdf"
                | "extraction_failed"
                | "invalid_fields"
                | "malformed_mime"
                | "missing_fields"
                | "resource_limit"
                | "unsupported_part"
        ) {
            result["reason"] = json!(reason)
        }
    }
    Ok(result)
}
fn classify(candidate: &Value) -> Option<&'static str> {
    let model = env::var("SAFE_EMAIL_MODEL").ok()?;
    if model.is_empty() {
        return None;
    }
    let url = reqwest::Url::parse(
        &env::var("OLLAMA_URL").unwrap_or_else(|_| "http://localhost:11434".into()),
    )
    .ok()?
    .join("/api/generate")
    .ok()?;
    let body = json!({
        "model":model, "stream":false,
        "system":"Classify this invoice candidate. Choose unsure when these fields are insufficient.",
        "prompt":candidate.to_string(),
        "format":{"type":"string","enum":["invoice","other","unsure"]},
        "options":{"temperature":0,"num_predict":16}
    });
    let res = crate::client(5)
        .ok()?
        .post(url)
        .json(&body)
        .send()
        .ok()?
        .error_for_status()
        .ok()?;
    let data = crate::bounded_json(res, 65536).ok()?;
    match serde_json::from_str::<String>(data["response"].as_str()?)
        .ok()?
        .as_str()
    {
        "invoice" => Some("invoice"),
        "other" => Some("other"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worker_deadline_returns_resource_limit() {
        // The worker needs to stay alive through the deadline regardless of QEMU arguments.
        let dir = tempdir().unwrap();
        let worker = dir.path().join("worker");
        fs::write(&worker, "#!/bin/sh\nexec /bin/sleep 10\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&worker, fs::Permissions::from_mode(0o700)).unwrap();
        let row = extract_with_timeout(
            b"synthetic",
            worker.to_str().unwrap(),
            Duration::from_millis(50),
        )
        .unwrap();
        assert_eq!(
            row,
            json!({"status":"quarantine","reason":"resource_limit"})
        );
    }
}
