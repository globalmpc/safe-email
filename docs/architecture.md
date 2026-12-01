# Architecture

The Rust host collects Gmail messages, runs extraction in an offline VM, and queues validated invoice fields for review. The Notion writer runs separately and creates Pending summaries for finance to review in Notion.

| Stage | Responsibility |
| --- | --- |
| Gmail collector | Fetch raw MIME with read-only credentials. Keep originals and SQLite checkpoints in the local raw store. |
| Extraction worker | Parse supported text and PDFs in a disposable VM with bounded input, memory, and runtime. |
| Rust gate and classifier | Validate the untrusted frame outside the VM. Classify accepted fields with local rules or the optional Ollama server. |
| Notion writer | Publish one Pending summary per ingestion ID. Finance checks the vendor account and updates the status in Notion. |

## Gate contract

The gate reads one EOF-terminated frame of up to 64 ASCII bytes. The format is `v1|<supplier>|<currency>|<minor_units>`. The `v1` prefix identifies the wire schema. The package version follows its own release sequence.

| Field | Accepted values |
| --- | --- |
| Supplier | `V01` or `V02` |
| Currency | `USD` or `KRW` |
| Amount | One or more ASCII decimal digits representing an unsigned 64-bit integer. Leading zeros are allowed. |

A valid frame yields `REVIEW <supplier> <currency> <minor_units>` on stdout and exit status 0. The amount is printed in normalized decimal form. Invalid frames and input read failures yield `QUARANTINE` on stderr and exit status 1. Quarantine is a routing signal. The caller is responsible for storage, retention, and job timeouts, including deadlines for a worker that leaves its input stream open.

| Demo scenario | Expected path |
| --- | --- |
| Invoice PDF | The worker emits `v1\|V01\|USD\|1200`. The gate returns `REVIEW V01 USD 1200` for a USD 12.00 candidate. |
| Encrypted ZIP | The worker holds the attachment before producing a frame. |
| Unexpected field | The gate rejects `v1\|V01\|USD\|1200\|extra`. |

## Host and guest boundary

The Rust watcher launches a separate Rust processor with an allowlisted environment. The processor runs one offline QEMU guest, bounds its output, and validates the returned bytes with the same gate crate used by the standalone gate CLI. Accepted amounts are serialized as decimal strings to preserve the full unsigned 64-bit range. Quarantine ends processing before the review queue.

The writer and collector retain separate containers, credentials, and mounts. The Rust host opens the existing SQLite databases and reads existing JSON queue records.

## Original design

The [original design files](design/) describe an earlier workflow with local verification before delivery. The current writer sends Pending rows to Notion for finance to review there.
