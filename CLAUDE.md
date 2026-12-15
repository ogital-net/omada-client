# omada-client

A Rust client library for the TP-Link Omada REST API.

## Project Overview

- **API spec**: `oas.json` (OpenAPI 3.0.1 — Omada Open API v0.1)
- **Scope**: Only a subset of endpoints from the spec will be implemented; add methods as needed rather than generating the full spec
- **Rust edition / MSRV**: Edition 2024, `rust-version = "1.88"`
- **HTTP transport**: Pluggable `HttpClient` trait in `src/http_client.rs` built on `http` + `bytes`; `reqwest` is an optional default feature and `hyper-util` is an optional feature
- **JSON backend**: Selectable mutually exclusive features (`serde_json` default, `sonic-rs`, `simd-json`)

## Development Commands

```sh
cargo build
cargo test
cargo clippy -- -W clippy::pedantic
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
```

Run `cargo clippy -- -W clippy::pedantic` after each change. Clippy warnings are not gospel — suppress them with `#[allow(...)]` when they conflict with readability or the Rust API Guidelines. Prefer idiomatic, readable code over mechanical lint compliance.

## Architecture

- All public API methods live on `OmadaClient<H>` in `src/lib.rs` (defaulting `H = reqwest::Client` when the `reqwest` feature is enabled)
- The client holds the normalized base URL, `omadacId`, credentials, an `HttpClient`, and shared token state (`Clone` when `H: Clone`)
- Pluggable HTTP transport lives in `src/http_client.rs` (`HttpClient` trait, blanket impls for `&H`/`Arc<H>`/`Box<H>`, optional `reqwest` and `hyper-util` impls, internal request builder, and `TRACE` logging with sensitive header redaction)
- Public request/response types are generated at build time by `build.rs` from `oas.json` + `models.json` into `$OUT_DIR/models.rs` and re-exported through `src/models.rs` and the crate root via `pub use models::*`
  - To add models for a new endpoint, add its `operationId` to `"operations"` in `models.json` (transitive `$ref` dependencies are pulled in automatically); add optional `"rename"` / `"field_overrides"` entries only when customizing names or requiredness
  - Non-schema types (`Page<T>`, `GroupProfileType`, query-param structs like `DeviceListParams`) live by hand in `src/models.rs`
- Internal-only types (e.g. auth request bodies, token structs) stay in `src/lib.rs` alongside the code that uses them
- Each client instance manages its access token lifetime with fast-path `RwLock` reads and serialized async refresh (`futures_util::lock::Mutex`) to prevent concurrent refresh races, plus automatic re-authentication fallback for `client_credentials` clients

## Method Naming

Follow the [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/checklist.html):

| Pattern | Convention |
|---|---|
| Getters | `field_name()` — no `get_` prefix (C-GETTER) |
| Conversions to owned | `to_foo()` |
| Conversions borrowing | `as_foo()` |
| Consuming conversions | `into_foo()` |
| Casing | `snake_case` for functions/methods, `CamelCase` for types (C-CASE) |
| Constructors | Associated `new` / `with_*` methods, no bare functions (C-CTOR) |
| Word order | Object–verb–qualifier, e.g. `sites_list`, `device_reboot` (C-WORD-ORDER) |

Map OAS `operationId` camelCase names to idiomatic `snake_case`, dropping redundant words:

| OAS operationId | Rust method name |
|---|---|
| `getUser` | `user()` |
| `modifyUser` | `update_user()` |
| `deleteUser` | `delete_user()` |
| `getSiteTemplateEntity` | `site_template()` |
| `updateSiteTemplateEntity` | `update_site_template()` |

## Dependencies to Add

This is a library crate — only specify the minimal features actually needed. Do **not** use catch-all feature flags like `tokio/full`; let consumers choose their runtime configuration.

```toml
[dependencies]
reqwest = { version = "0.12", features = ["json"] }
tokio = { version = "1", features = ["rt"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
```

## Error Handling

- Define a crate-level `Error` enum using `thiserror`
- Wrap `reqwest::Error` and API-level errors (non-2xx responses with Omada error body)
- Return `Result<T, crate::Error>` from all public async methods

## URL Structure

All endpoints follow the pattern:

```
{base_url}/openapi/{version}/{omadacId}/sites/{siteId}/...
```

Store `base_url` and `omadacId` on the client. Pass `site_id` as a parameter to methods that require it.  Version can be hardcoded.

## Testing

- Use [`wiremock`](https://crates.io/crates/wiremock) for all HTTP-level tests. Spin up a `MockServer`, mount `Mock` handlers that assert the exact method, path, query params, headers, and JSON body prescribed by the spec, then assert on the response values.
- Tests live in a `#[cfg(test)]` module inside the relevant source file.
- Each auth grant type (client credentials, authorization code, refresh token) must have its own test that verifies spec compliance.
- Error paths (e.g. non-zero `errorCode` body) must also be covered.

```toml
[dev-dependencies]
wiremock = "0.6"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

## Code Style

- `#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]` on all request/response structs
- `#[serde(rename_all = "camelCase")]` to match the JSON field casing in the API
- Use `Option<T>` for fields marked optional in the spec
- Avoid `unwrap()`/`expect()` in library code; propagate errors with `?`
- Every public field on a public type must have a `///` doc comment sourced from the spec's `description`. Lightly edit for Rust doc conventions (backtick literals, wrap at ~100 chars) but preserve the original meaning.
