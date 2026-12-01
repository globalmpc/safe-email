# Contributing

Use Linux or macOS and stable Rust with Cargo, rustfmt, and Clippy.
From the repository root, run the same Cargo checks as CI.

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
```

These checks run without service credentials. Use synthetic fixtures for email, invoices, and extracted fields. Document user-visible changes under **Unreleased** in the changelog. For changes to the gate, describe how candidate fields, quarantine behavior, and wire compatibility are affected.

Report security issues privately as described in the [security policy](SECURITY.md).

For changes to the guest or extractor, run `./scripts/demo` with Docker. It checks a PDF invoice and an encrypted ZIP in QEMU. [Native processor guide](docs/offline-processor.md)

## Preparing a release

Use the Cargo workspace version for both binaries. Run the checks above and move the **Unreleased** notes to a dated heading in the changelog.
