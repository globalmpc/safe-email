# Safe Email

Safe Email watches a Gmail inbox for invoice emails and extracts the supplier, currency, and amount in an offline VM. Finance reviews the extracted fields in a private Notion database. Original messages and attachments stay on the processing machine.

![Synthetic demo output. The PDF invoice for supplier V01 and USD 12.00 is ready for verification. The encrypted ZIP is quarantined.](docs/img/fixture-demo.png)

## Quick start

From the repository root, run the demo with Docker and BuildKit. No credentials are needed.

```sh
./scripts/demo
```

The first build downloads dependencies. The demo runs offline and checks two outcomes. The PDF invoice goes to review and the encrypted ZIP goes to quarantine.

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

## How it works

The watcher fetches matching messages with read-only Gmail access. A disposable VM extracts invoice fields offline. A Rust gate checks the supplier code, currency, and amount before a candidate enters the review queue. Unsupported attachments and invalid fields go to quarantine.

The writer sends validated summaries to Notion as **Pending**. If you enable Ollama for ambiguous candidates, the configured server also receives the supplier code, currency, and amount. [Architecture and gate contract](docs/architecture.md) · [Optional classifier](docs/offline-processor.md#classification)

## Troubleshooting and contributing

- Diagnose a quarantined message, inspect storage, or trace a missing Notion row. [Operations guide](docs/operations.md)
- Build the workspace, run tests, or change the offline extractor. [Contributing](CONTRIBUTING.md) · [Processor guide](docs/offline-processor.md)
- Report a vulnerability privately or check release notes. [Security policy](SECURITY.md) · [Changelog](CHANGELOG.md)

## License

[MIT License](LICENSE).
