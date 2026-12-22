-- SQLite compares these timestamps as text. Match Diesel's UTC bindings:
-- YYYY-MM-DD HH:MM:SS[.fraction]+00:00, omitting the fraction at whole seconds.
-- SQLite can't alter a column default in place. Rebuild the two cursor tables,
-- preserving explicit Diesel timestamps (including sub-millisecond precision).
CREATE TABLE posts_new (
    id integer NOT NULL PRIMARY KEY AUTOINCREMENT,
    feed_id integer NOT NULL REFERENCES feeds (id) ON DELETE CASCADE,
    title text,
    url text,
    authors text,
    published_at timestamp NOT NULL DEFAULT (strftime ('%Y-%m-%dT%H:%M:%fZ', 'now')),
    updated_at timestamp,
    description text,
    content text,
    bookmarked boolean NOT NULL DEFAULT FALSE,
    is_read boolean NOT NULL DEFAULT FALSE,
    is_archived boolean NOT NULL DEFAULT FALSE,
    created_at timestamp NOT NULL DEFAULT (replace(strftime ('%Y-%m-%d %H:%M:%f+00:00', 'now'), '.000+', '+')),
    thumbnail_url text,
    CONSTRAINT unique_post_per_feed UNIQUE (feed_id, url)
);

INSERT INTO posts_new
SELECT
    id,
    feed_id,
    title,
    url,
    authors,
    published_at,
    updated_at,
    description,
    content,
    bookmarked,
    is_read,
    is_archived,
    replace(replace(replace(created_at, 'T', ' '), '.000Z', 'Z'), 'Z', '+00:00'),
    thumbnail_url
FROM
    posts;

-- Deleted posts may still have their IDs in post_archive. Never reuse them.
DELETE FROM sqlite_sequence
WHERE name = 'posts_new';

UPDATE
    sqlite_sequence
SET
    name = 'posts_new'
WHERE
    name = 'posts';

DROP TABLE posts;

ALTER TABLE posts_new RENAME TO posts;

CREATE INDEX idx_posts_feed_id ON posts (feed_id);

CREATE INDEX idx_posts_created_at ON posts (created_at DESC, id DESC);

CREATE TABLE post_archive_new (
    id integer NOT NULL PRIMARY KEY,
    title text,
    url text,
    authors text,
    published_at timestamp NOT NULL DEFAULT (strftime ('%Y-%m-%dT%H:%M:%fZ', 'now')),
    description text,
    content text,
    archived_at timestamp NOT NULL DEFAULT (replace(strftime ('%Y-%m-%d %H:%M:%f+00:00', 'now'), '.000+', '+')),
    user_id integer NOT NULL REFERENCES local_users (id) ON DELETE CASCADE
);

INSERT INTO post_archive_new
SELECT
    id,
    title,
    url,
    authors,
    published_at,
    description,
    content,
    replace(replace(replace(archived_at, 'T', ' '), '.000Z', 'Z'), 'Z', '+00:00'),
    user_id
FROM
    post_archive;

DROP TABLE post_archive;

ALTER TABLE post_archive_new RENAME TO post_archive;

CREATE INDEX idx_post_archive_archived_at ON post_archive (archived_at DESC, id DESC);

CREATE INDEX idx_post_archive_user_id ON post_archive (user_id);

