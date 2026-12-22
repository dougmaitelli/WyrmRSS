-- Rebuild the owner columns without the desktop's implicit admin default.
-- The existing admin, settings and instance configuration stay intact.
-- All replacement tables retain the original column order.
CREATE TABLE folders_new (
    id integer NOT NULL PRIMARY KEY AUTOINCREMENT,
    name text NOT NULL,
    user_id integer NOT NULL REFERENCES local_users (id) ON DELETE CASCADE
);

INSERT INTO folders_new
SELECT
    *
FROM
    folders;

CREATE TABLE feeds_new (
    id integer NOT NULL PRIMARY KEY AUTOINCREMENT,
    title text NOT NULL,
    url text NOT NULL,
    ttl integer NOT NULL DEFAULT 900,
    filters text NOT NULL DEFAULT '[]',
    last_fetched_at timestamp,
    created_at timestamp NOT NULL DEFAULT (strftime ('%Y-%m-%dT%H:%M:%fZ', 'now')),
    folder_id integer REFERENCES folders_new (id) ON DELETE SET NULL,
    is_paused boolean NOT NULL DEFAULT FALSE,
    display_mode text NOT NULL DEFAULT 'river' CHECK (display_mode IN ('river', 'feed_only', 'radar')),
    last_error text,
    etag text,
    last_modified text,
    user_id integer NOT NULL REFERENCES local_users (id) ON DELETE CASCADE
);

INSERT INTO feeds_new
SELECT
    *
FROM
    feeds;

CREATE TABLE webhooks_new (
    id integer NOT NULL PRIMARY KEY AUTOINCREMENT,
    name text NOT NULL,
    url text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('discord', 'slack', 'custom')),
    payload_template text,
    created_at timestamp NOT NULL DEFAULT (strftime ('%Y-%m-%dT%H:%M:%fZ', 'now')),
    user_id integer NOT NULL REFERENCES local_users (id) ON DELETE CASCADE
);

INSERT INTO webhooks_new
SELECT
    *
FROM
    webhooks;

CREATE TABLE host_credentials_new (
    id integer NOT NULL PRIMARY KEY AUTOINCREMENT,
    host text NOT NULL,
    kind text NOT NULL CHECK (kind IN ('basic_auth', 'custom_header')),
    name text NOT NULL,
    secret text NOT NULL,
    created_at timestamp NOT NULL DEFAULT (strftime ('%Y-%m-%dT%H:%M:%fZ', 'now')),
    user_id integer NOT NULL REFERENCES local_users (id) ON DELETE CASCADE
);

INSERT INTO host_credentials_new
SELECT
    *
FROM
    host_credentials;

CREATE TABLE post_archive_new (
    id integer NOT NULL PRIMARY KEY,
    title text,
    url text,
    authors text,
    published_at timestamp NOT NULL DEFAULT (strftime ('%Y-%m-%dT%H:%M:%fZ', 'now')),
    description text,
    content text,
    archived_at timestamp NOT NULL DEFAULT (strftime ('%Y-%m-%dT%H:%M:%fZ', 'now')),
    user_id integer NOT NULL REFERENCES local_users (id) ON DELETE CASCADE
);

INSERT INTO post_archive_new
SELECT
    *
FROM
    post_archive;

CREATE TABLE sessions_new (
    token_hash text NOT NULL PRIMARY KEY,
    expires_at timestamp NOT NULL,
    last_seen_at timestamp NOT NULL,
    user_id integer NOT NULL REFERENCES local_users (id) ON DELETE CASCADE,
    auth_method text NOT NULL CHECK (auth_method IN ('password', 'oidc', 'desktop')),
    created_at timestamp NOT NULL DEFAULT CURRENT_TIMESTAMP
);

INSERT INTO sessions_new
SELECT
    *
FROM
    sessions;

CREATE TABLE shortcut_overrides_new (
    user_id integer NOT NULL REFERENCES local_users (id) ON DELETE CASCADE,
    shortcut_action text NOT NULL,
    key TEXT NOT NULL,
    PRIMARY KEY (user_id, shortcut_action),
    UNIQUE (user_id, key)
);

INSERT INTO shortcut_overrides_new
SELECT
    *
FROM
    shortcut_overrides;

-- INT rather than INTEGER keeps the primary key from auto-assigning a rowid.
CREATE TABLE settings_new (
    user_id int NOT NULL PRIMARY KEY REFERENCES local_users (id) ON DELETE CASCADE,
    page_size integer NOT NULL DEFAULT 100,
    read_mode text NOT NULL DEFAULT 'on_open' CHECK (read_mode IN ('on_open', 'on_scroll', 'manually', 'disabled')),
    expire_read_after_days integer,
    expire_unread_after_days integer,
    read_delay_secs integer NOT NULL DEFAULT 0
);

INSERT INTO settings_new
SELECT
    *
FROM
    settings;

-- Diesel runs migrations in a transaction, where PRAGMA foreign_keys cannot
-- be changed. Only stage dependent rows if DROP TABLE will cascade to them.
CREATE TEMP TABLE saved_posts AS
SELECT
    *
FROM
    posts
WHERE (
    SELECT
        foreign_keys
    FROM
        pragma_foreign_keys);

CREATE TEMP TABLE saved_expired_posts AS
SELECT
    *
FROM
    expired_posts
WHERE (
    SELECT
        foreign_keys
    FROM
        pragma_foreign_keys);

CREATE TEMP TABLE saved_feed_icons AS
SELECT
    *
FROM
    feed_icons
WHERE (
    SELECT
        foreign_keys
    FROM
        pragma_foreign_keys);

CREATE TEMP TABLE saved_feed_webhooks AS
SELECT
    *
FROM
    feed_webhooks
WHERE (
    SELECT
        foreign_keys
    FROM
        pragma_foreign_keys);

-- Keep the high-water marks even if the highest IDs have been deleted.
DELETE FROM sqlite_sequence
WHERE name IN ('folders_new', 'feeds_new', 'webhooks_new', 'host_credentials_new');

UPDATE
    sqlite_sequence
SET
    name = name || '_new'
WHERE
    name IN ('folders', 'feeds', 'webhooks', 'host_credentials');

-- feed_webhooks references both parents. Restore feeds before dropping
-- webhooks so SQLite can resolve both foreign keys during the cascade.
DROP TABLE feeds;

ALTER TABLE feeds_new RENAME TO feeds;

DROP TABLE folders;

ALTER TABLE folders_new RENAME TO folders;

DROP TABLE webhooks;

DROP TABLE host_credentials;

DROP TABLE post_archive;

DROP TABLE sessions;

DROP TABLE shortcut_overrides;

DROP TABLE settings;

ALTER TABLE webhooks_new RENAME TO webhooks;

ALTER TABLE host_credentials_new RENAME TO host_credentials;

ALTER TABLE post_archive_new RENAME TO post_archive;

ALTER TABLE sessions_new RENAME TO sessions;

ALTER TABLE shortcut_overrides_new RENAME TO shortcut_overrides;

ALTER TABLE settings_new RENAME TO settings;

CREATE UNIQUE INDEX idx_folders_user_name_lower ON folders (user_id, LOWER(name));

CREATE UNIQUE INDEX idx_feeds_user_url ON feeds (user_id, url);

CREATE UNIQUE INDEX idx_host_credentials_user_host ON host_credentials (user_id, host);

CREATE INDEX idx_post_archive_archived_at ON post_archive (archived_at DESC, id DESC);

CREATE INDEX idx_sessions_expires_at ON sessions (expires_at);

CREATE INDEX idx_webhooks_user_id ON webhooks (user_id);

CREATE INDEX idx_post_archive_user_id ON post_archive (user_id);

INSERT INTO posts
SELECT
    *
FROM
    saved_posts;

DROP TABLE saved_posts;

INSERT INTO expired_posts
SELECT
    *
FROM
    saved_expired_posts;

DROP TABLE saved_expired_posts;

INSERT INTO feed_icons
SELECT
    *
FROM
    saved_feed_icons;

DROP TABLE saved_feed_icons;

INSERT INTO feed_webhooks
SELECT
    *
FROM
    saved_feed_webhooks;

DROP TABLE saved_feed_webhooks;

