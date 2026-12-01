use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run_gate(frame: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_safe-email-gate"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(frame).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn emits_review_for_an_allowed_frame() {
    let output = run_gate(b"v1|V01|USD|1200");
    assert!(output.status.success());
    assert_eq!(output.stdout, b"REVIEW V01 USD 1200\n");
    assert!(output.stderr.is_empty());
}

#[test]
fn enforces_the_byte_limit() {
    let frame = format!("v1|V02|KRW|{:053}", 1);
    assert_eq!(frame.len(), 64);
    let output = run_gate(frame.as_bytes());
    assert!(output.status.success());
    assert_eq!(output.stdout, b"REVIEW V02 KRW 1\n");
    assert_quarantine(format!("{frame}0").as_bytes());
}

#[test]
fn rejects_invalid_frames_without_echoing_input() {
    for frame in [
        &b""[..],
        b"v2|V01|USD|1200",
        b"v1|V03|USD|1200",
        b"v1|V01|EUR|1200",
        b"v1|V01|USD|",
        b"v1|V01|USD|+1",
        b"v1|V01|USD|18446744073709551616",
        b"v1|V01|USD|1200\n",
        b"v1|V01|USD|1200|extra",
        b"v1|V01|USD|\xff",
    ] {
        assert_quarantine(frame);
    }
}

fn assert_quarantine(frame: &[u8]) {
    let output = run_gate(frame);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert_eq!(output.stderr, b"QUARANTINE\n");
}
