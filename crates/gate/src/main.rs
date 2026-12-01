// Run outside the disposable worker. stdin is an untrusted worker frame.
// Wire format (ASCII, no newline): schema|supplier code|currency|minor units
use std::io::{self, Read};

use safe_email_gate::validate;

fn main() {
    let mut frame = Vec::new();
    let read_ok = io::stdin().take(65).read_to_end(&mut frame).is_ok();
    if let Some(c) = read_ok.then(|| validate(&frame)).flatten() {
        println!("REVIEW {} {} {}", c.supplier, c.currency, c.minor);
    } else {
        eprintln!("QUARANTINE");
        std::process::exit(1);
    }
}
