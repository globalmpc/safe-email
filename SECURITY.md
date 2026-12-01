# Security policy

## Report a vulnerability

Email the organization contact at `mpc@globalmpc.tech` with the subject **Safe Email security report** to request a private discussion with the maintainer. Include the affected version and a brief description. Keep credentials, original messages, invoices, and sensitive reproduction details out of the initial email and public issues.

## Handling invoice data

Use synthetic messages when testing. The offline VM extracts invoice fields, and the Rust gate checks their format. A forged invoice can pass those checks. Before marking a row Verified in Notion, verify the supplier, currency, and amount through an independently opened vendor account. [Architecture](docs/architecture.md)
