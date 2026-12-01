# Send invoice candidates to Notion

## Set up a test database

Import the CSV into a private Notion database, then check the property types below. Rows named **Example** are sample data. You can also create an empty database with the same properties. [Invoice table CSV](safe-email-invoices-template.csv)

| Property | Type |
| --- | --- |
| Name | Title |
| Ingestion ID | Text |
| Supplier | Text |
| Currency | Text |
| Minor Units | Text (recommended) or Number |
| Classification | Text |
| Review Status | Select with `Pending`, `Verified`, and `Rejected` |

The writer stores USD in cents and KRW in whole won. Use **Text** for Minor Units in a new database to preserve every supported amount exactly. Existing **Number** properties work up to 9,007,199,254,740,991 minor units.

### Display the invoice amount

Add a **Formula** property named **Amount** and paste the formula below. This is a one-time setup step for both imported and manually created databases.

```text
lets(
  units, format(prop("Minor Units")),
  padded, repeat("0", max(0, 3 - length(units))) + units,
  point, length(padded) - 2,
  ifs(
    !test(units, "^[0-9]+$"), "",
    prop("Currency") == "USD", "USD " + substring(padded, 0, point) + "." + substring(padded, point),
    prop("Currency") == "KRW", "KRW " + units,
    ""
  )
)
```

In the finance view, show **Amount** beside **Supplier** and hide **Currency** and **Minor Units**. Keep both source properties in the database. For example, `10000` displays as **USD 100.00** or **KRW 10000**, depending on the currency. [Notion formula syntax](https://www.notion.com/help/formula-syntax)

### Connect the writer

Create an internal Notion connection with **Read content** and **Insert content**, then connect it only to the test invoice database. In the database settings, select **Manage data sources → Copy data source ID**. Save the connection secret as `NOTION_TOKEN` and the data source ID as `NOTION_DATA_SOURCE_ID` in the root `.env`. [Notion connections](https://developers.notion.com/guides/connections-and-tokens/overview), [Find a data source ID](https://developers.notion.com/reference/retrieve-a-data-source)

## Automatic delivery and review

Start both services with `docker compose up -d`. The writer checks the local queue every 15 seconds, including candidates queued before startup. It sends validated fields to the configured database with **Review Status** set to **Pending**. Give finance staff edit access and a view filtered to Pending. They check each invoice against the vendor account and choose **Verified** or **Rejected** in Notion.

For native development, run `target/debug/safe-email --env-file .env writer` with the same review queue as the watcher. The default is `$RAW_STORE_DIR/review` when a raw store is configured.

## Delivery problems

Check `docker compose logs writer` for the ingestion ID. The writer retries failed deliveries and records completed ones in its SQLite ledger. It reuses matching rows regardless of the finance decision. Duplicate IDs or conflicting fields require investigation.

Run one writer deployment per data source and preserve its state volume across restarts. Connection failures before a create is sent are retried automatically. After a timeout or another uncertain outcome, the writer checks for the row on later passes and holds further creates for that ID.

To release a hold, first stop the writer and verify that the original request has finished and the destination has no row with that ingestion ID. The release command also checks the configured data source for the row before clearing the hold. Restarting the writer then retries delivery.

```sh
docker compose stop writer
docker compose run --rm writer writer --release INGESTION_ID
docker compose start writer
```
