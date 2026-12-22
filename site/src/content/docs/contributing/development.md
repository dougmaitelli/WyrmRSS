---
title: Development
description: Fork Wyrm and run the server and web UI locally for development.
sidebar:
  order: 1
---

Thanks for your interest in contributing to Wyrm.

While LLM-assisted contributions are welcome, please make sure you understand
the codebase by reading through Wyrm's architecture in [Architecture](/design/architecture/), and that
you understand every line you push. Wyrm is built out of a passion for free
software and strives to deliver quality, maintainable software for everyone.

## Prerequisites

- Rust (stable toolchain), plus nightly for `rustfmt`
- PostgreSQL client development files (such as `libpq-dev`), plus a PostgreSQL server for PostgreSQL tests
- Node.js
- pnpm
- [cargo-machete](https://github.com/bnjbvr/cargo-machete) and
  [pg_format](https://github.com/darold/pgFormatter) 5.11, used by the lint
  script
- [mprocs](https://github.com/pvolok/mprocs) (optional, runs backend and frontend together)

## Fork and clone

Fork [wyrmrss/WyrmRSS](https://github.com/wyrmrss/WyrmRSS) on GitHub, then clone
your fork:

```bash
git clone git@github.com:<your-username>/WyrmRSS.git
cd WyrmRSS
```

## Configure

Copy the example config:

```bash
cp config/wyrm-example.toml config/wyrm.toml
```

Then edit `config/wyrm.toml`:

- Leave `database_connection` commented out to use SQLite at `data/wyrm.db`, or set it to a [PostgreSQL connection string](/configuration/server/#postgresql).
- Set `port = 3001`. The frontend dev server sends `/api` requests to
  `localhost:3001`.
- Keep `public_url = "http://localhost:5173"`, the address of the frontend dev
  server.

The server runs database migrations on startup, so an empty database is enough.

## Run

Start the backend from the repository root:

```bash
cargo run -p wyrm_server
```

In a second terminal, start the frontend:

```bash
cd web
pnpm install
pnpm dev
```

Or run both at once with `mprocs` from the repository root.

Open Wyrm at <http://localhost:5173>.

## Run the tests

Backend tests run against the Postgres database in `config/wyrm.toml`.
If you use SQLite locally, set `WYRM_DATABASE_CONNECTION` to a dedicated Postgres test database.

```bash
cargo test
```

`cargo test` also regenerates the TypeScript types in `web/src/types/`.

## Lint

Run all linters before you open a pull request:

```bash
./scripts/lint.sh
```

This runs `rustfmt` (nightly), `clippy` and `cargo machete` on the backend and
desktop app, `pg_format` on the SQL migrations, and `eslint` on the frontend.
`rustfmt` and `pg_format` rewrite files in place, and the script lists any
files they changed. CI runs the same checks.
