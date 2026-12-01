# Gmail collector

The Rust Gmail client fetches one Gmail message by ID and returns its decoded MIME bytes. It uses Gmail's `users.messages.get` with `format=raw` and requests only `id` and `raw`. The collector treats the MIME as opaque bytes. [Gmail API reference](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.messages/get)

## Unattended access

1. Select a Google Cloud project and enable the Gmail API in that project. [Enable Gmail](https://console.cloud.google.com/apis/library/gmail.googleapis.com)
2. In Google Auth Platform, add the `https://www.googleapis.com/auth/gmail.readonly` scope under **Data Access**. For a personal test account, choose **External** and add the mailbox under **Test users**.
3. Under **Clients**, create a **Web application**. Add `https://developers.google.com/oauthplayground` as an authorized redirect URI. Save its client ID and secret privately.
4. In the Playground gear menu, select **Use your own OAuth credentials**, **Offline**, and the consent prompt. Enter your client ID and secret. [Google OAuth Playground](https://developers.google.com/oauthplayground/)
5. Authorize the Gmail read-only scope as the target mailbox and exchange the authorization code. In the root `.env`, set `GMAIL_REFRESH_TOKEN` to the refresh token and set the matching `GMAIL_CLIENT_ID` and `GMAIL_CLIENT_SECRET`.

External apps in Testing receive seven-day Gmail refresh grants. On revocation, repeat consent, update `GMAIL_REFRESH_TOKEN`, and recreate the watcher. [Google token expiration](https://developers.google.com/identity/protocols/oauth2#expiration)

## Optional manual checks

The watcher discovers message IDs automatically. The steps below are for developers testing the Gmail client on its own.

### Get a read-only access token

For a short manual test, follow the authorization steps above and put the returned access token in `GMAIL_ACCESS_TOKEN`. Leave the three offline credentials empty in this mode.

### Find the Gmail API message ID

To test extraction and Notion as well as Gmail fetching, send a new plain-text email with the subject `Safe Email Local Test` and this body. Leave the signature and attachments out of this test message.

```text
Supplier: V01
Currency: USD
Amount: 12.00
```

In Step 3 of the Playground, select **GET**, paste this request URI, and click **Send the request**.

```text
https://gmail.googleapis.com/gmail/v1/users/me/messages?q=in%3Ainbox%20subject%3A%22Safe%20Email%20Local%20Test%22&fields=messages(id)
```

Copy the matching entry's `messages[].id` value for the manual smoke command. If the query returns no entries, check the test account, inbox, and subject. [Gmail message list API](https://developers.google.com/workspace/gmail/api/reference/rest/v1/users.messages/list)

### Run the live smoke check

Create `.env` from `.env.example` if needed, then configure one of the authorization modes above. From the repository root, run the commands below, replacing `GMAIL_API_ID` with the ID you copied.

```sh
cargo build --locked --workspace
target/debug/safe-email --env-file .env smoke GMAIL_API_ID
```

Success prints only the byte count. The smoke check discards the message after the process exits. Keep tokens and raw email out of the repository and logs.

## Collector interface

Gmail requests use a 30-second deadline. The collector caps raw-message JSON responses at 40 MiB and decodes the base64url MIME after checking the response ID.

The collector passes the opaque bytes, Gmail message ID, and a trusted mailbox identifier to the restricted raw store. It deduplicates by mailbox and Gmail message ID so a retry reuses the same ingestion record. The OAuth token stays in the collector. [Inspect the raw store](operations.md#where-is-the-ingestion-database)
