---
title: Server configuration
description: Startup settings for the Wyrm server and web UI.
sidebar:
  order: 1
---

## Server

Startup settings can be configured via environment variables (prefixed `WYRM_`) or `config/wyrm.toml`.

| Variable | Default | Description |
| --- | --- | --- |
| `WYRM_BIND` | `0.0.0.0` | IP address to bind to |
| `WYRM_PORT` | `3001` | Port to listen on |
| `WYRM_DATABASE_CONNECTION` | `data/wyrm.db` | SQLite file path or PostgreSQL connection string |
| `WYRM_DATABASE_POOL_SIZE` | `30` | Max database connection pool size |
| `WYRM_PUBLIC_URL` | _(required)_ | URL you open Wyrm on, e.g. `https://rss.example.com`. The server won't start without it, since sign-in uses it for secure cookies and CSRF checks. For OIDC it must use HTTPS, see [OIDC](/configuration/oidc/) |
| `WYRM_OIDC_ISSUER_URL` | _(none)_ | Enable optional OIDC using this provider's issuer URL |
| `WYRM_OIDC_CLIENT_ID` | _(none)_ | Registered OIDC client ID |
| `WYRM_OIDC_CLIENT_SECRET` | _(none)_ | OIDC client secret; omit for public clients |
| `WYRM_OIDC_ALLOWED_SUBJECTS` | _(none)_ | Optional comma-separated `sub` allowlist; unset allows any user authenticated by the provider |

OIDC is disabled by default. See [OpenID Connect (OIDC)](/configuration/oidc/) for provider registration, configuration, and session behavior.

## Database

`wyrm-server` selects the database at startup. `WYRM_DATABASE_CONNECTION` overrides `database_connection` in `config/wyrm.toml`. If the configured database can't be opened or migrated, startup fails rather than falling back to another database.

:::caution[Upgrading or switching databases]
Back up your database before upgrading. Wyrm applies schema migrations to the selected database on startup, but it doesn't copy data between databases. Keep your existing PostgreSQL connection string. If you used the former default without setting it, explicitly set `postgres://wyrm:wyrm@localhost/wyrm` before upgrading.
:::

### SQLite

Leave the connection unset for `data/wyrm.db`, or set a plain file path such as `/var/lib/wyrm/wyrm.db`. Relative paths start at the server's working directory, not the config directory. In Docker the default is `/app/data/wyrm.db`.

Use a persistent directory writable by the server. To back up SQLite, stop the server and copy the entire database directory, including any journal files, or use SQLite's online backup feature.

### PostgreSQL

Supply a `postgres://` or `postgresql://` URL, or a libpq keyword/value string. For example, choose one of these in `config/wyrm.toml`:

```toml
database_connection = "postgresql://wyrm:password@db.example.com/wyrm"
# database_connection = "host=db.example.com dbname=wyrm user=wyrm password=password"
```

Create the database first. The connecting role needs permission to connect, create and alter schema objects for migrations, and read and write application data. Make the `pg_trgm` extension available and either install it in that database beforehand or grant the role permission to create it (`CREATE` on the database for this trusted extension).

## Web UI

| Variable | Default | Description |
| --- | --- | --- |
| `WYRM_BACKEND_URL` | `http://wyrm-server:3001` in Docker, `http://localhost:3001` from source | URL of the Wyrm server that the web UI sends `/api/` requests to |
