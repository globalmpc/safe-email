# Offline invoice processor

The processor starts one disposable QEMU guest per MIME message. It boots an x86-64 Linux kernel and an in-memory guest filesystem, then passes the input on a read-only block device. No guest NIC, shared host filesystem, or credentials are configured. A private temporary directory holds the input device image while QEMU runs. The supervisor deletes it when the job ends. [QEMU invocation options](https://www.qemu.org/docs/master/system/invocation.html)

The guest handles plain text and text PDFs. It recognizes explicit `Supplier:`, `Currency:`, and `Amount:` lines. It ignores inline HTML and holds unsupported attachments, archives, encrypted PDFs, malformed messages, and conflicting or missing invoice data. PDF text is extracted with Poppler. The Rust gate runs on the host and validates the guest's candidate frame before review.

The supervisor caps input at 8 MiB, guest memory at 768 MiB, QEMU runtime at 90 seconds, and captured output at 256 bytes per stream. The guest also caps MIME depth and part count, PDF pages, parser CPU and memory, and individual PDF commands. The host returns `quarantine` for held input and invalid frames, or `error` for operational failures such as a failed VM boot.

## Run with a synthetic email

Build the x86-64 guest with Docker and BuildKit, then run it with `qemu-system-x86_64`. On Apple Silicon, Docker Desktop builds the AMD64 guest under emulation. Install the separate host emulator with `brew install qemu` on macOS, and confirm `command -v qemu-system-x86_64` prints a path. [Homebrew QEMU package](https://formulae.brew.sh/formula/qemu)

Run these commands from the workspace root with Python 3.9+ and the project's build tools.

```sh
cargo build --locked --workspace
docker build --target guest --platform linux/amd64 --output type=local,dest=target/guest .
python3 tests/fixtures/demo-message.py pdf > target/pdf.eml
target/debug/safe-email extract "$(command -v qemu-system-x86_64)" < target/pdf.eml
```

The PDF returns a review candidate classified as `invoice` with amount `1200` in minor units. Generate the encrypted archive example by replacing `pdf` with `zip` in the fixture command. That command also requires the `zip` utility. The processor should return `quarantine` and exit with status 1. An operational error exits with status 2.

## Process a stored email

After building the guest and Rust gate as above, run this command with an ingestion ID from the collector. Replace `INGESTION_ID` with the returned ID.

```sh
target/debug/safe-email --env-file .env \
  process INGESTION_ID "$(command -v qemu-system-x86_64)"
```

Reviewable results are queued under `$RAW_STORE_DIR/review` unless `REVIEW_QUEUE_DIR` is set. Repeating the command reuses an identical queued record.

A `quarantine` result exits with status 1 and stops the Notion handoff. The guest can include a fixed reason such as `missing_fields` or `unsupported_part`. The processor exposes only recognized reason codes. Use the [structured Gmail test message](gmail-collector.md#find-the-gmail-api-message-id) to exercise the review path.

The collector checks expiry before reading the MIME and starts the processor with only optional classifier settings. The processor then starts QEMU with a separate empty environment. Run the supervisor as a dedicated unprivileged account, and build the guest from trusted source and packages.

## Classification

An accepted frame with a positive amount is an invoice candidate under the default rule. Zero-amount candidates default to `unsure`. The optional classifier interface receives only the supplier code, currency, and amount in minor units. It accepts `invoice`, `other`, or `unsure`. Configure `SAFE_EMAIL_MODEL` and the trusted server address `OLLAMA_URL` to enable Ollama for zero-amount candidates. Every candidate still needs human verification.
