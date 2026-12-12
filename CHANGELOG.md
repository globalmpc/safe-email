# Changelog

## Unreleased

### Documentation

- The README explains the problem Safe Email solves, what each application has proven, and every step of the pipeline, with figures and an animated walkthrough. `docs/figures/render.mjs` renders the still figures.

### Initial implementation

- Watch a Gmail inbox using read-only OAuth access and configurable subject phrases. SQLite checkpoints let the watcher resume after downtime.
- Store original messages locally with stable ingestion IDs, UTC creation timestamps, and an expiry purge command.
- Extract invoice fields in an offline QEMU guest. The Rust gate validates supplier codes, currencies, and integer amounts. Unsupported attachments and invalid fields go to quarantine.
- Classify candidates with local rules or an optional Ollama server. Queue invoices and uncertain results for human review.
- Start the watcher and writer together with Docker Compose. Publish pending summaries automatically so finance can verify or reject invoices in Notion. Retries reuse matching rows and preserve previous decisions. The finance view shows currency and amount together, such as USD 100.00.
- Run the synthetic PDF and encrypted ZIP demo with `./scripts/demo`. The Gmail and Notion services share a root configuration file and receive only their own credentials.
