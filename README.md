<p align="center"><img src="docs/img/hero.png" alt="Safe Email: read invoice emails without opening them. Each email is read in a disposable VM with no network, and at most 64 bytes leave it for review. No network or credentials in the VM, a 90 second limit, and seven fields sent to Notion." width="100%" /></p>

**Safe Email watches a Gmail inbox for invoice emails, reads each one in a disposable offline VM, and sends only the supplier, currency, and amount to a private Notion database, where finance verifies every invoice.** Original messages and attachments stay on the processing machine.

[The problem](#the-problem-and-the-answer) · [What it helps you solve](#what-it-helps-you-solve) · [How it works](#how-it-works) · [Try the demo](#try-the-demo) · [Connect Gmail and Notion](#connect-gmail-and-notion) · [Finance workflow](#finance-workflow) · [Limits](#limits) · [Repository map](#repository-map)

## The problem and the answer

| The problem | What Safe Email does | The proof |
| --- | --- | --- |
| Invoice attachments are opened by people, on laptops signed in to email and other work accounts. | A fresh QEMU VM reads each email offline, with no network card, no credentials, a read-only disk, and a 90 second limit. | `./scripts/demo` runs two synthetic emails through the VM with Docker networking turned off. |
| An email can claim any supplier and any amount. | A Rust gate outside the VM accepts one frame of up to 64 bytes, with known supplier codes and currencies only. Everything else goes to quarantine. | The [gate tests](crates/gate/tests/cli.rs) cover an allowed frame, the 64-byte limit, and invalid frames. |
| Review tools copy whole emails into more places. | Notion receives seven properties per invoice: the three checked fields, a name, the ingestion ID, the classification, and the review status. It never receives the sender, subject, or body. | [`writer.rs`](crates/host/src/writer.rs) builds each row. Finance then checks it in the vendor's own portal. |

<img src="docs/img/without-and-with.gif" alt="The same two invoice emails handled by hand and through Safe Email. By hand, a person opens the PDF and the ZIP on a connected laptop and copies the amount from the email. Through Safe Email, an offline VM reads each email, the PDF becomes a Pending Notion row for V01 USD 12.00, the encrypted ZIP is quarantined, and finance verifies the row in the vendor portal." width="100%" />

## What it helps you solve

<img src="docs/img/applications.png" alt="Six applications with their status: read invoices without opening attachments, let only known suppliers through, keep the mailbox and Notion keys apart, and use a model without showing it the email (all tested); contain a hostile attachment (built); real invoices from your suppliers (next)." width="100%" />

| Application | Status | Start here |
| --- | --- | --- |
| Read invoices without opening attachments | Tested | [Try the demo](#try-the-demo) |
| Contain a hostile attachment | Built | [Offline processor](docs/offline-processor.md) |
| Let only known suppliers through | Tested | [Gate contract](docs/architecture.md#gate-contract) |
| Keep the mailbox and Notion keys apart | Tested | [`compose.yaml`](compose.yaml) |
| Use a model without showing it the email | Tested | [Optional classifier](docs/offline-processor.md#classification) |
| Real invoices from your suppliers | Next | [Limits](#limits) |

**Tested** means an automated test or the demo shows it. **Built** means it is in the code but has no test of its own. **Next** means it is not built yet.

## How it works

<img src="docs/img/how-it-works.png" alt="Five steps: watch Gmail with read-only access, keep the original on this machine, read it in a fresh offline VM with no network card, no credentials, a read-only disk, 90 seconds and 768 MiB, check the fields with a Rust gate outside the VM, and review a Pending row in Notion. Archives, encrypted PDFs, unknown suppliers and timeouts go to quarantine with no Notion row." width="100%" />

1. **Watch Gmail.** The watcher lists inbox messages whose subject matches `GMAIL_WATCH_SUBJECTS`, using a grant with the `gmail.readonly` scope. It fetches only each message's raw MIME and resumes from a saved checkpoint after downtime.
2. **Keep the original.** Each message is saved under an ingestion ID in an owner-only folder on the processing machine. The watcher deletes it once `RAW_RETENTION_SECONDS` has passed.
3. **Read it offline.** A separate processor boots one QEMU guest per message, with no network card, an empty environment, and the message on a read-only disk. The guest gets 768 MiB, one CPU, and 90 seconds, and its output is capped at 256 bytes.
4. **Extract three fields.** Inside the guest, a parser running as `nobody` looks for `Supplier:`, `Currency:`, and `Amount:` lines in plain text or PDF text. Archives, encrypted PDFs, unsupported attachments, and missing or conflicting fields are held.
5. **Check them outside the VM.** The Rust gate accepts one frame such as `v1|V01|USD|1200`, up to 64 bytes, with supplier `V01` or `V02` and currency `USD` or `KRW`. Anything else goes to quarantine, and a quarantined email gets no Notion row.
6. **Classify.** A positive amount is an invoice. A zero amount is `unsure`, unless you configure an Ollama model, which sees only the three fields and must answer `invoice`, `other`, or `unsure`.
7. **Deliver.** A separate writer, which holds only the Notion token, creates one **Pending** row per ingestion ID. Retries reuse the row.
8. **Verify.** Finance checks each Pending row in the vendor's own portal and marks it **Verified** or **Rejected**.

The animation walks through the same eight steps with the demo invoice. [Architecture and gate contract](docs/architecture.md)

<img src="docs/img/how-it-works.gif" alt="The eight steps in order: watch the inbox read-only, keep the original on this machine, one fresh VM per email, find three fields or hold the email, check the frame outside the VM, label the candidate without the email, one Pending row per email, and a person decides." width="100%" />

## Try the demo

From the repository root, run the demo with Docker and BuildKit. No credentials are needed.

```sh
./scripts/demo
```

The first build downloads dependencies. The demo runs offline and checks two outcomes. The PDF invoice goes to review and the encrypted ZIP goes to quarantine.

![Synthetic demo output. The PDF invoice for supplier V01 and USD 12.00 is ready for verification. The encrypted ZIP is quarantined.](docs/img/fixture-demo.png)

## Connect Gmail and Notion

Use Docker with Compose and BuildKit, a test Gmail inbox, and a private Notion database. Run the commands below from the project root.

1. On first setup, create your local configuration file. If you already have a `.env`, skip to step 2.

   ```sh
   cp .env.example .env
   ```

2. Open `.env` and fill in the settings for both services.

   - **Gmail watcher.** Set `GMAIL_CLIENT_ID`, `GMAIL_CLIENT_SECRET`, and `GMAIL_REFRESH_TOKEN` for the test inbox. Keep `GMAIL_MAILBOX_ID` stable so the watcher can resume its saved checkpoint. [Get Gmail credentials](docs/gmail-collector.md#unattended-access)
   - **Notion writer.** Set `NOTION_TOKEN` to the connection secret and `NOTION_DATA_SOURCE_ID` to the invoice table’s data source ID. [Connect the invoice database](docs/notion-writer.md#set-up-a-test-database)

3. Start both background services.

   ```sh
   docker compose up -d
   ```

4. Once the watcher is polling (see Docker’s watcher logs), send a plain-text message to the test inbox with the subject **Safe Email Local Test** and this body.

   ```text
   Supplier: V01
   Currency: USD
   Amount: 12.00
   ```

   The supported supplier codes are `V01` and `V02`. Use two decimal places for USD (`100.00`) and whole units for KRW (`100`). An unsupported code or amount format sends the message to quarantine with `invalid_fields`.

5. Open the invoice database in Notion. The test invoice appears as **Pending** with supplier `V01` and **Amount** `USD 12.00` in the configured finance view.

## Finance workflow

Open the private invoice database and filter **Review Status** to **Pending**. Check the supplier, currency, and amount in the vendor portal using your usual bookmark. Set the status to **Verified** when the details match or **Rejected** when they differ. Finance needs edit access to the Notion rows. All email and attachment handling runs on the processing machine.

If you enable Ollama for ambiguous candidates, the configured server also receives the supplier code, currency, and amount. [Optional classifier](docs/offline-processor.md#classification)

## Limits

- **Synthetic invoice format only.** The guest reads explicit `Supplier:`, `Currency:`, and `Amount:` lines, two supplier codes, and two currencies. Real vendor invoices need their own parser.
- **It does not detect forged invoices.** An invoice with a known supplier code and a plausible amount passes every check, so the verify step in Notion is required. [Security policy](SECURITY.md)
- **Plain text and text PDFs only.** HTML-only emails and scanned images give the parser no fields, so they are held.
- **QEMU is the boundary.** With Compose, QEMU runs in the watcher container, which also holds the Gmail grant and the raw store. Keep the image and QEMU up to date.

## Troubleshooting and contributing

- Diagnose a quarantined message, inspect storage, or trace a missing Notion row. [Operations guide](docs/operations.md)
- Build the workspace, run tests, or change the offline extractor. [Contributing](CONTRIBUTING.md) · [Processor guide](docs/offline-processor.md)
- Report a vulnerability privately or check release notes. [Security policy](SECURITY.md) · [Changelog](CHANGELOG.md)

## Repository map

| Path | What it holds |
| --- | --- |
| [`crates/gate`](crates/gate) | The Rust gate: frame format, allowlists, and a standalone CLI |
| [`crates/host`](crates/host) | The `safe-email` binary: Gmail watcher, raw store, VM supervisor, review queue, and Notion writer |
| [`guest/`](guest) | The guest's init script and the Python extractor that runs inside the VM |
| [`scripts/demo`](scripts/demo) | The offline demo with two synthetic emails |
| [`tests/fixtures/`](tests/fixtures) | The generator for the synthetic demo messages |
| [`compose.yaml`](compose.yaml) | The watcher and writer services, with separate credentials and volumes |
| [`docs/`](docs) | Collector, processor, writer, and operations guides. [`docs/figures/render.mjs`](docs/figures/render.mjs) renders the still figures. |

## License

[MIT License](LICENSE).
