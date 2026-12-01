# Operate Safe Email

Run Compose commands from the project root. For first-time setup, follow the [quick start and connection steps](../README.md#connect-gmail-and-notion).

## Why was my message quarantined?

Check the watcher log for the ingestion ID and reason.

```sh
docker compose logs --tail=30 watcher
```

| Reason | What to check |
| --- | --- |
| `invalid_fields` | Use supplier `V01` or `V02`. Write USD with two decimal places (`100.00`) and KRW in whole won (`100`). |
| `missing_fields` | Include separate `Supplier:`, `Currency:`, and `Amount:` lines in the plain-text body or a supported PDF. |
| `resource_limit` | Try a message with smaller or fewer attachments. |
| `unsupported_part` | Check for archives or unsupported attachments. |

A quarantined message produces no Notion row. For a test, send a new message using the [sample body](../README.md#connect-gmail-and-notion). [Extraction limits and supported formats](offline-processor.md)

## Where is the ingestion database?

Compose stores SQLite at `/data/raw/ingestion.sqlite` inside the named raw-store volume. To see recent ingestion IDs, UTC creation dates, and storage status, run this read-only command.

```sh
docker compose exec -T watcher safe-email recent
```

A row marked `stored` means the original was saved. Its extraction can still end in quarantine. Older records without a creation date display `unknown`.

## Why is there no Notion row?

1. Run `docker compose ps` and confirm both services are running.
2. Check the watcher log. On the first run, send a new inbox message after the watcher announces its subject filter. Look for `Queued for Notion` and the ingestion ID.
3. Run `docker compose logs --tail=30 writer`. The writer checks the queue every 15 seconds. Search the database by ingestion ID with view filters cleared. New rows have **Pending** status.

For Gmail authorization errors, check the [mailbox credentials](gmail-collector.md#unattended-access). For writer errors, check the [Notion connection, required properties, and retry behavior](notion-writer.md).

## Change subjects or restart the stack

Set comma-separated subject phrases in the root `.env`. The default is `Safe Email Local Test`.

```dotenv
GMAIL_WATCH_SUBJECTS='Safe Email Local Test,Vendor Invoice,AP Test Invoice'
```

Run `docker compose up -d` to apply the change. A new filter starts scanning from the current time. Restarts with the same mailbox and filter resume from a saved checkpoint. Completed scans overlap by one minute. Completed and held message IDs suppress automatic reprocessing. Systemic failures leave the checkpoint in place. Only messages still matching the inbox query can be recovered.

Use `docker compose down` to stop both services. Keep the same Compose project name and named volumes when restarting or upgrading.

## Retry extraction or purge expired originals

The watcher holds messages with unusable Gmail payloads and retries a message-specific processor failure once before holding it. It logs the failure and continues scanning. To retry a stored original manually before it expires, replace `INGESTION_ID` with the ID from the watcher log. For a fetch hold, the log gives the Gmail message ID for manual ingestion.

```sh
docker compose run --rm watcher process INGESTION_ID
```

The mailbox and Gmail message ID identify an ingestion across retries. Reprocessing preserves the original ID and expiry. The writer picks up reviewable results automatically.

Set `RAW_RETENTION_SECONDS` for new originals. The watcher deletes expired originals at the start of each poll. The raw store blocks reads after expiry and retains the ingestion record to prevent re-creation. If the watcher is stopped or you ingest manually, use the following command to purge expired originals. The operator manages disk encryption and backups.

```sh
docker compose run --rm watcher purge
```

## Native CLI and upgrades

For native runs, set `RAW_STORE_DIR` to a dedicated absolute path outside the repository. The app creates it with owner-only permissions. It contains `ingestion.sqlite` and originals named by ingestion ID. After the [native build](offline-processor.md), run `target/debug/safe-email --env-file .env watch` or ingest one message manually.

```sh
target/debug/safe-email --env-file .env ingest GMAIL_API_ID
```

Use the [Gmail API message ID](gmail-collector.md#find-the-gmail-api-message-id) and a stable `GMAIL_MAILBOX_ID`. Native cleanup uses `safe-email purge` with `RAW_STORE_DIR` set.

When upgrading from split configuration files, copy both sets of settings into the root `.env`. Rebuild from the original project directory with `docker compose up -d --build`. When upgrading from a version without checkpoints, manually ingest any earlier messages you need.
