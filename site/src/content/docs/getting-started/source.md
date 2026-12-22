---
title: Build from source
description: Build and run the Wyrm server and web UI from source.
sidebar:
  order: 4
---

Steps on how to build Wyrm from source. For a full example deployment with
nginx and OpenRC, see [Alpine Linux](/getting-started/alpine/).

## Prerequisites

- Rust (stable toolchain)
- PostgreSQL client development files (`libpq-dev` on Debian/Ubuntu), even for SQLite. SQLite is bundled; no database server is required.
- Node.js
- pnpm

## Build from source

First clone the repository:

```bash
git clone git@github.com:wyrmrss/WyrmRSS.git
```

Run the backend:

```bash
cargo run -p wyrm_server
```

The server reads configuration from `config/wyrm.toml` in the working directory. Copy and edit the example:

```bash
cp config/wyrm-example.toml config/wyrm.toml
```

Then install dependencies and run the frontend:

```bash
export WYRM_BACKEND_URL="http://localhost:3001"

cd web
pnpm install
pnpm build
pnpm preview
```

## Configuration

Backend configuration via  `config/wyrm.toml`:

```toml
port = 3001
public_url = "http://localhost:3000" # required, the URL you open Wyrm on
# database_connection = "data/wyrm.db" # SQLite (default)
# database_connection = "postgres://wyrm:wyrm@localhost/wyrm" # PostgreSQL instead
database_pool_size = 25      # default 30
```

Settings can also be overridden with environment variables prefixed `WYRM_`, e.g. `WYRM_PORT=8080`.

Open Wyrm at <http://localhost:3000>.
