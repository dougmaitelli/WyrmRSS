---
title: Making changes
description: Rules to follow when you change the backend, the database or the API types.
sidebar:
  order: 2
---

A few rules keep the codebase consistent. For where new code belongs, see
[Architecture](/design/architecture/).

## Generated TypeScript types

The frontend types in `web/src/types/` are generated from Rust structs.
Any struct that derives `ts_rs::TS` with `#[ts(export)]` writes its TypeScript
file when you run `cargo test`.

If you add or change any of those structs, run `cargo test` and commit the
regenerated files with your change. Don't edit files in `web/src/types/` by
hand, the next `cargo test` overwrites them.

## Errors

Fallible backend code returns `WyrmResult<T>`, defined in `crates/utils`, which
wraps `WyrmError`. `WyrmError` holds one enum per kind of error, such as
`InputError` or `AuthError`, each in its own file in
`crates/utils/src/error/kinds/`. Each kind sets the HTTP status of its errors
and, for errors a user can see, a code.

An error response contains only the code and the values its message needs:

```json
{ "code": "input.password_too_short", "params": { "min": 8 } }
```

An error without a code sends `{}`, and the frontend shows "Something went
wrong". The `#[error]` text never leaves the server. Server errors (5xx) are
logged at `error` level, client errors (4xx) at `debug`.

To add an error a user can see:

1. Add a variant to its kind and give it a status in `status()`.
2. Add a `WyrmErrorCode` variant in `crates/utils/src/error/code.rs`, named
   `<kind>.<name>`, and return it from the kind's `code()`.
3. If the message needs values, such as a minimum length, return them from the
   kind's `params()`. Never put internal error text, such as database or
   connection pool errors, in them.
4. Add the English message to `web/src/locales/en.json` as `error.<code>`, with
   `{{name}}` for each value.
5. Run `cargo test` to regenerate `web/src/types/WyrmErrorCode.ts`.

Keep each kind's variants, and the arms of `status()`, `code()` and `params()`,
in alphabetical order, and `code.rs` sorted by code.

## Database migrations

The server supports Postgres and SQLite, and the desktop app uses SQLite.
Every schema change needs two migrations:

- `migrations/` for Postgres
- `migrations_sqlite/` for SQLite

The SQLite schema is shared. `migrations_sqlite_server/` runs afterward on
the server only, for server-specific defaults such as requiring first-run setup.
Use unique migration versions across both SQLite directories.

Create them with the [diesel CLI](https://diesel.rs/guides/getting-started),
built with both backends:

```bash
cargo install diesel_cli --no-default-features --features "postgres sqlite-bundled"
```

Generate the Postgres migration, write `up.sql` and `down.sql`, then run it to
regenerate `crates/database/src/schema.rs`:

```bash
diesel migration generate <description>
diesel migration run --database-url postgres://wyrm:wyrm@localhost/wyrm
```

Use a development Postgres database, even if you normally run Wyrm with SQLite.

Generate the SQLite migration, write its SQL, then regenerate
`crates/database/src/schema_sqlite.rs`:

```bash
diesel migration generate <description> --config-file diesel-sqlite.toml
./scripts/gen-sqlite-schema.sh
```

Commit both migrations and both schema files. Don't edit the schema files by
hand.

## Before you push

Run `cargo test` and `./scripts/lint.sh`, see [Development](/contributing/development/).
