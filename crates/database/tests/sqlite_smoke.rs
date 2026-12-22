//! Runtime checks for the SQLite backend.
//!
//! The postgres model tests need a live server, so they run against CI's
//! service container. SQLite needs no server, so this drives the real thing
//! end to end against a temp file: pragmas, the JSON `Filters` mapping,
//! `TimestamptzSqlite`, the row-by-row insert path, and FK cascade.
//!
//! Run with:
//!   cargo test -p database --no-default-features --features sqlite
#![cfg(feature = "sqlite")]

use chrono::{DateTime, TimeDelta, Utc};
use database::{
    DatabasePool,
    create_pool,
    establish_sync_connection,
    models::{
        archive::PostArchive,
        feed::{DisplayMode, Feed, FeedInsertForm, FeedUpdateForm},
        local_user::{LocalUser, LocalUserInsertForm},
        post::{Post, PostInsertForm},
        session::{AuthMethod, Session, SessionInsertForm},
    },
    newtypes::{FeedId, Filters, PostId, UserId},
    run_migrations,
    schema::posts,
    views::{
        archive::PostArchiveQuery,
        fever,
        post::{PostOrder, PostQuery},
    },
};
use diesel::prelude::*;
use diesel_async::RunQueryDsl;
use wyrm_utils::{
    config::WyrmStartupConfig,
    error::{DatabaseError, ServerError, WyrmError},
};

/// A migrated database in a uniquely named temp file, plus its pool.
struct TestDb {
    pool: DatabasePool,
    path: String,
}

impl TestDb {
    async fn new(label: &str) -> Self {
        let path = std::env::temp_dir()
            .join(format!(
                "wyrm_smoke_{label}_{}.db",
                Utc::now()
                    .timestamp_nanos_opt()
                    .expect("timestamp in range")
            ))
            .to_string_lossy()
            .into_owned();

        let conf = WyrmStartupConfig {
            database_connection: path.clone(),
            database_pool_size: 4,
            ..Default::default()
        };

        let mut conn = establish_sync_connection(&conf).expect("should open sqlite file");
        run_migrations(&mut conn).expect("should apply migrations");
        drop(conn);

        let pool = create_pool(&conf).await.expect("should build pool");
        Self { pool, path }
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        // WAL mode leaves sidecar files next to the database.
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.path));
        }
    }
}

#[derive(QueryableByName)]
struct PragmaI32 {
    #[diesel(sql_type = diesel::sql_types::Integer)]
    value: i32,
}

#[derive(QueryableByName)]
struct PragmaText {
    #[diesel(sql_type = diesel::sql_types::Text)]
    value: String,
}

fn feed_form(url: &str, filters: Option<Filters>) -> FeedInsertForm {
    FeedInsertForm {
        title: "smoke feed".to_string(),
        url: url.to_string(),
        ttl: 60,
        filters,
        user_id: UserId(1),
        folder: None,
        display_mode: DisplayMode::default(),
    }
}

fn post_form(feed_id: FeedId, url: &str) -> PostInsertForm {
    PostInsertForm {
        feed_id,
        title: Some(format!("post {url}")),
        url: Some(url.to_string()),
        thumbnail_url: None,
        authors: None,
        // left to the column default, which is the case that forces the
        // row-by-row insert path on sqlite
        published_at: None,
        updated_at: None,
        description: None,
        content: None,
        created_at: None,
    }
}

fn session_form(token_hash: &str, expires_at: DateTime<Utc>) -> SessionInsertForm {
    SessionInsertForm {
        token_hash: token_hash.to_string(),
        user_id: UserId(1),
        auth_method: AuthMethod::Password,
        expires_at,
        last_seen_at: Utc::now(),
    }
}

#[tokio::test]
async fn session_expiry_comparisons_work_on_timestamptz_sqlite() {
    let db = TestDb::new("sessions").await;
    // Whole seconds, so values compare equal after a database round trip.
    let now = DateTime::from_timestamp(Utc::now().timestamp(), 0).expect("timestamp in range");

    Session::create(&db.pool, session_form("expired", now - TimeDelta::hours(1)))
        .await
        .expect("create should succeed");
    Session::create(&db.pool, session_form("active", now + TimeDelta::hours(1)))
        .await
        .expect("create should succeed");

    assert!(
        Session::find_active(&db.pool, "expired")
            .await
            .expect("find should succeed")
            .is_none(),
        "expired session should not be found"
    );
    assert!(
        Session::refresh(&db.pool, "expired", now + TimeDelta::hours(12))
            .await
            .expect("refresh should succeed")
            .is_none(),
        "expired session should not be revived"
    );

    let extended = now + TimeDelta::hours(12);
    let refreshed = Session::refresh(&db.pool, "active", extended)
        .await
        .expect("refresh should succeed")
        .expect("active session should refresh");
    assert_eq!(refreshed.expires_at, extended);

    // A fresh database per test, so the purge count is exact.
    assert_eq!(
        Session::delete_expired(&db.pool)
            .await
            .expect("delete_expired should succeed"),
        1
    );
    assert!(
        Session::find_active(&db.pool, "active")
            .await
            .expect("find should succeed")
            .is_some(),
        "active session should survive the purge"
    );
}

/// The pragmas are set per connection by the pool's setup hook. Without
/// `foreign_keys` every ON DELETE clause in the schema is inert.
#[tokio::test]
async fn pool_connections_have_pragmas_applied() {
    let db = TestDb::new("pragmas").await;
    let mut conn = db.pool.get().await.expect("should check out a connection");

    // `PRAGMA x` takes no column alias; the pragma_* table-valued functions do.
    let fk = diesel::sql_query("SELECT foreign_keys AS value FROM pragma_foreign_keys")
        .get_result::<PragmaI32>(&mut conn)
        .await
        .expect("should read foreign_keys");
    assert_eq!(fk.value, 1, "foreign_keys must be ON or cascades no-op");

    let journal = diesel::sql_query("SELECT journal_mode AS value FROM pragma_journal_mode")
        .get_result::<PragmaText>(&mut conn)
        .await
        .expect("should read journal_mode");
    assert_eq!(journal.value.to_lowercase(), "wal");

    // this pragma's column is `timeout`, not `busy_timeout`
    let busy = diesel::sql_query("SELECT timeout AS value FROM pragma_busy_timeout")
        .get_result::<PragmaI32>(&mut conn)
        .await
        .expect("should read busy_timeout");
    assert_eq!(busy.value, 5000);
}

/// `filters` is `text[]` on postgres and a JSON string on sqlite; the models
/// name one type either way, so the mapping has to survive a round trip.
#[tokio::test]
async fn filters_round_trip_through_json() {
    let db = TestDb::new("filters").await;
    let filters = Filters(vec![Some("url:ads".to_string()), Some("spam".to_string())]);

    let created = Feed::create(&db.pool, feed_form("https://example.com/a", Some(filters)))
        .await
        .expect("should create feed");
    assert_eq!(
        created.filters.0,
        vec![Some("url:ads".to_string()), Some("spam".to_string())],
        "filters should survive the insert"
    );

    // Re-read so the value comes back through FromSql rather than RETURNING.
    let fetched = Feed::get(&db.pool, created.user_id, created.id)
        .await
        .expect("should get");
    assert_eq!(fetched.filters.0, created.filters.0);

    // The column default is the JSON literal '[]', not NULL.
    let empty = Feed::create(&db.pool, feed_form("https://example.com/b", None))
        .await
        .expect("should create feed without filters");
    assert!(
        empty.filters.0.is_empty(),
        "default should be an empty list"
    );
}

#[tokio::test]
async fn subscriptions_are_per_user_and_cascade_on_account_deletion() {
    let db = TestDb::new("owners").await;
    let other = LocalUser::create(
        &db.pool,
        LocalUserInsertForm {
            username: "reader".into(),
            password_hash: None,
            oidc_subject: Some("reader".into()),
        },
    )
    .await
    .unwrap();
    let subscribe = |user_id| FeedInsertForm {
        user_id,
        folder: Some("News".into()),
        ..feed_form("https://example.com/shared", None)
    };
    let owner_feed = Feed::create(&db.pool, subscribe(UserId(1))).await.unwrap();
    let other_feed = Feed::create(&db.pool, subscribe(other.id)).await.unwrap();
    assert_ne!(owner_feed.folder_id, other_feed.folder_id);
    assert!(Feed::create(&db.pool, subscribe(other.id)).await.is_err());

    LocalUser::delete(&db.pool, other.id).await.unwrap();
    assert!(matches!(
        Feed::get(&db.pool, other.id, other_feed.id).await,
        Err(WyrmError::Database(DatabaseError::NotFound))
    ));
    let kept = Feed::get(&db.pool, UserId(1), owner_feed.id).await.unwrap();
    assert_eq!(kept.folder_id, owner_feed.folder_id);
}

/// Timestamps are TEXT under sqlite; the strftime defaults in the migration
/// have to parse back as UTC-aware values via `TimestamptzSqlite`.
#[tokio::test]
async fn timestamp_defaults_read_back_as_utc() {
    let db = TestDb::new("timestamps").await;
    let before = Utc::now();

    let feed = Feed::create(&db.pool, feed_form("https://example.com/ts", None))
        .await
        .expect("should create feed");

    let after = Utc::now();
    assert!(
        feed.created_at >= before - chrono::Duration::seconds(5)
            && feed.created_at <= after + chrono::Duration::seconds(5),
        "created_at {} should sit near now ({before} .. {after})",
        feed.created_at
    );
    assert!(feed.last_fetched_at.is_none());
}

// One row per page forces every timestamp (including ties) through a bound cursor.
// Bound the loop so a repeated page fails instead of hanging.
async fn assert_pages(pool: &DatabasePool, expected: &[PostId]) {
    for order in [PostOrder::Oldest, PostOrder::Newest] {
        let mut post_cursor = None;
        let mut archive_cursor = None;
        for i in 0..expected.len() {
            let id = match order {
                PostOrder::Oldest => expected[i],
                PostOrder::Newest => expected[expected.len() - 1 - i],
            };
            let page = PostQuery {
                order: Some(order),
                cursor: post_cursor,
                ..Default::default()
            }
            .list(pool, UserId(1), 1)
            .await
            .unwrap();
            let archived = PostArchiveQuery {
                order: Some(order),
                cursor: archive_cursor,
                ..Default::default()
            }
            .list(pool, UserId(1), 1)
            .await
            .unwrap();
            assert_eq!(page.items[0].id, id);
            assert_eq!(archived.items[0].id, id);
            assert_eq!(page.next_page.is_some(), i + 1 < expected.len());
            assert_eq!(archived.next_page.is_some(), i + 1 < expected.len());
            post_cursor = page.next_page;
            archive_cursor = archived.next_page;
        }
    }
}

#[tokio::test]
async fn default_timestamps_page_posts_and_archives_in_both_orders() {
    let db = TestDb::new("cursor_defaults").await;
    let feed = Feed::create(&db.pool, feed_form("https://example.com/feed", None))
        .await
        .unwrap();
    let forms = ["one", "two", "three"].map(|url| post_form(feed.id, url));
    let posts = Post::create_many(&db.pool, forms.into()).await.unwrap();
    let mut ids = Vec::new();
    for post in posts {
        ids.push(post.id);
        PostArchive::create(&db.pool, (post, feed.user_id).into())
            .await
            .unwrap();
    }
    assert_eq!(ids.len(), 3);
    assert_pages(&db.pool, &ids).await;
}

#[tokio::test]
async fn legacy_timestamps_sort_with_diesel_values_and_keep_subsecond_precision() {
    use diesel::connection::SimpleConnection;

    let db = TestDb::new("cursor_upgrade").await;
    let mut conn = SqliteConnection::establish(&db.path).unwrap();
    conn.batch_execute(include_str!(
        "../../../migrations_sqlite/2026-12-21-000002-0000_sortable_timestamps/down.sql"
    ))
    .unwrap();
    conn.batch_execute(
        "INSERT INTO feeds (id, user_id, title, url) VALUES (1, 1, 'feed', 'https://example.com');
         INSERT INTO posts (id, feed_id, created_at) VALUES
           (1, 1, '2020-01-01T10:00:00.000Z'),
           (2, 1, '2020-01-01 10:00:00.123001+00:00'),
           (3, 1, '2020-01-01T10:00:00.123Z'),
           (4, 1, '2020-01-01 10:00:00.123+00:00');
         INSERT INTO post_archive (id, user_id, archived_at) SELECT id, 1, created_at FROM posts;
         INSERT INTO posts (id, feed_id) VALUES (99, 1);
         DELETE FROM posts WHERE id = 99;",
    )
    .unwrap();
    conn.batch_execute(include_str!(
        "../../../migrations_sqlite/2026-12-21-000002-0000_sortable_timestamps/up.sql"
    ))
    .unwrap();
    drop(conn);

    assert_pages(&db.pool, &[PostId(1), PostId(3), PostId(4), PostId(2)]).await;
    let owner = UserId(1);
    let cutoff = "2020-01-01T10:00:00.123001Z".parse().unwrap();
    fever::mark_feed_read(&db.pool, owner, FeedId(1), cutoff)
        .await
        .unwrap();
    assert_eq!(Post::expire_read(&db.pool, owner, 1).await.unwrap(), 3);
    let kept = Post::get(&db.pool, owner, PostId(2)).await.unwrap();
    assert_eq!(kept.created_at, cutoff);

    let next = Post::create_many(&db.pool, vec![post_form(FeedId(1), "next")])
        .await
        .unwrap();
    assert_eq!(next[0].id, PostId(100));
}

/// `create_many` inserts row by row on sqlite. It must still honour
/// ON CONFLICT DO NOTHING and return only the rows actually inserted.
#[tokio::test]
async fn create_many_inserts_and_skips_conflicts() {
    let db = TestDb::new("create_many").await;
    let feed = Feed::create(&db.pool, feed_form("https://example.com/many", None))
        .await
        .expect("should create feed");

    let inserted = Post::create_many(
        &db.pool,
        vec![
            post_form(feed.id, "https://example.com/p1"),
            post_form(feed.id, "https://example.com/p2"),
        ],
    )
    .await
    .expect("should insert posts");
    assert_eq!(inserted.len(), 2);

    // p1 duplicates an existing (feed_id, url); p3 is new.
    let second = Post::create_many(
        &db.pool,
        vec![
            post_form(feed.id, "https://example.com/p1"),
            post_form(feed.id, "https://example.com/p3"),
        ],
    )
    .await
    .expect("should insert posts");
    assert_eq!(
        second.len(),
        1,
        "the conflicting row should be skipped, not error"
    );
    assert_eq!(second[0].url.as_deref(), Some("https://example.com/p3"));

    // published_at came from the column default, so it must have parsed.
    assert!(second[0].published_at <= Utc::now() + chrono::Duration::seconds(5));
}

/// Proves the pragma actually has teeth: deleting a feed removes its posts.
#[tokio::test]
async fn deleting_a_feed_cascades_to_posts() {
    let db = TestDb::new("cascade").await;
    let feed = Feed::create(&db.pool, feed_form("https://example.com/cascade", None))
        .await
        .expect("should create feed");
    Post::create_many(&db.pool, vec![post_form(feed.id, "https://example.com/c1")])
        .await
        .expect("should insert post");

    let mut conn = db.pool.get().await.expect("should check out a connection");
    let before: i64 = posts::table
        .filter(posts::feed_id.eq(feed.id))
        .count()
        .get_result(&mut conn)
        .await
        .expect("should count posts");
    assert_eq!(before, 1);

    Feed::delete(&db.pool, feed.user_id, feed.id)
        .await
        .expect("should delete feed");

    let after: i64 = posts::table
        .filter(posts::feed_id.eq(feed.id))
        .count()
        .get_result(&mut conn)
        .await
        .expect("should count posts");
    assert_eq!(after, 0, "posts should cascade away with their feed");
}

#[tokio::test]
async fn rsshub_instance_persists_and_partial_updates_preserve_it() {
    use database::models::instance::{LocalInstance, LocalInstanceUpdateForm};

    fn form(instance: Option<Option<&str>>) -> LocalInstanceUpdateForm {
        LocalInstanceUpdateForm {
            registration_mode: None,
            feed_poll_interval_secs: None,
            manual_poll_interval_secs: None,
            http_timeout_secs: None,
            http_connect_timeout_secs: None,
            http_retries: None,
            http_user_agent: None,
            rsshub_instance: instance.map(|value| value.map(String::from)),
            allow_private_addresses: None,
            allow_password_login: None,
            fever_enabled: None,
        }
    }

    let db = TestDb::new("rsshub").await;
    assert_eq!(
        LocalInstance::get(&db.pool).await.unwrap().rsshub_instance,
        None
    );
    let mut seeded = form(None);
    seeded.http_user_agent = Some(Some("custom-agent".into()));
    LocalInstance::update(&db.pool, seeded).await.unwrap();
    LocalInstance::update(&db.pool, form(Some(Some("https://example.com/rsshub"))))
        .await
        .unwrap();
    let saved = LocalInstance::get(&db.pool).await.unwrap();
    assert_eq!(
        saved.rsshub_instance.as_deref(),
        Some("https://example.com/rsshub")
    );
    assert_eq!(saved.http_user_agent.as_deref(), Some("custom-agent"));
    let mut unrelated = form(None);
    unrelated.http_retries = Some(saved.http_retries + 1);
    let unchanged = LocalInstance::update(&db.pool, unrelated).await.unwrap();
    assert_eq!(unchanged.rsshub_instance, saved.rsshub_instance);
    let cleared = LocalInstance::update(&db.pool, form(Some(None)))
        .await
        .unwrap();
    assert_eq!(cleared.rsshub_instance, None);
    let mut clear_user_agent = form(None);
    clear_user_agent.http_user_agent = Some(None);
    let cleared = LocalInstance::update(&db.pool, clear_user_agent)
        .await
        .unwrap();
    assert_eq!(cleared.http_user_agent, None);
}

#[tokio::test]
async fn settings_expiry_can_be_set_and_cleared() {
    use database::models::settings::{Settings, SettingsUpdateForm};

    fn form(days: Option<Option<i32>>) -> SettingsUpdateForm {
        SettingsUpdateForm {
            user_id: UserId(1),
            page_size: None,
            read_mode: None,
            expire_read_after_days: days,
            expire_unread_after_days: days,
            read_delay_secs: None,
        }
    }

    let db = TestDb::new("settings_expiry").await;
    let saved = Settings::update(&db.pool, form(Some(Some(30))))
        .await
        .unwrap();
    assert_eq!(saved.expire_read_after_days, Some(30));
    assert_eq!(saved.expire_unread_after_days, Some(30));
    let mut unrelated = form(None);
    unrelated.page_size = Some(saved.page_size + 1);
    let unchanged = Settings::update(&db.pool, unrelated).await.unwrap();
    assert_eq!(unchanged.expire_read_after_days, Some(30));
    let cleared = Settings::update(&db.pool, form(Some(None))).await.unwrap();
    assert_eq!(cleared.expire_read_after_days, None);
    assert_eq!(cleared.expire_unread_after_days, None);
    assert_eq!(
        Settings::get(&db.pool, UserId(1)).await.unwrap().page_size,
        saved.page_size + 1
    );
}

#[tokio::test]
async fn feed_health_preserves_success_and_ignores_stale_results() {
    let db = TestDb::new("feed_health").await;
    let feed = Feed::create(
        &db.pool,
        FeedInsertForm {
            title: "Health".into(),
            url: "https://example.com/health".into(),
            ttl: 60,
            user_id: UserId(1),
            folder: None,
            filters: None,
            display_mode: DisplayMode::default(),
        },
    )
    .await
    .unwrap();
    assert!(feed.last_error.is_none());
    assert!(feed.last_fetched_at.is_none());

    let mut success_form = FeedUpdateForm::from_poll_result(&feed, &Ok(()));
    success_form.etag = Some(Some("etag-v1".into()));
    success_form.last_modified = Some(Some("yesterday".into()));
    let success = Feed::update(&db.pool, success_form).await.unwrap();
    assert!(success.last_fetched_at.is_some());
    assert_eq!(success.etag.as_deref(), Some("etag-v1"));
    assert_eq!(success.last_modified.as_deref(), Some("yesterday"));

    let failed_poll: wyrm_utils::result::WyrmResult<()> =
        Err(ServerError::Worker("boom".into()).into());
    let failed = Feed::update(
        &db.pool,
        FeedUpdateForm::from_poll_result(&feed, &failed_poll),
    )
    .await
    .unwrap();
    assert_eq!(failed.last_fetched_at, success.last_fetched_at);
    assert_eq!(failed.last_error.as_deref(), Some("feed.fetch_failed"));
    assert_eq!(failed.etag, success.etag);
    assert_eq!(failed.last_modified, success.last_modified);

    let mut recovered_form = FeedUpdateForm::from_poll_result(&feed, &Ok(()));
    recovered_form.etag = Some(None);
    recovered_form.last_modified = Some(None);
    let recovered = Feed::update(&db.pool, recovered_form).await.unwrap();
    assert!(recovered.last_error.is_none());
    assert!(recovered.etag.is_none() && recovered.last_modified.is_none());

    let updated = Feed::update(
        &db.pool,
        FeedUpdateForm {
            id: feed.id,
            user_id: feed.user_id,
            title: None,
            url: Some("https://example.com/new".into()),
            ttl: None,
            folder: None,
            filters: None,
            is_paused: None,
            last_fetched_at: Some(None),
            last_error: Some(None),
            etag: Some(None),
            last_modified: Some(None),
            expected_url: None,
            expected_filters: None,
            display_mode: None,
        },
    )
    .await
    .unwrap();
    assert!(updated.last_fetched_at.is_none());
    assert!(updated.etag.is_none() && updated.last_modified.is_none());

    // A poll of the old URL finishing after the edit is discarded.
    let stale = Feed::update(
        &db.pool,
        FeedUpdateForm::from_poll_result(&feed, &failed_poll),
    )
    .await;
    assert!(matches!(
        stale,
        Err(WyrmError::Database(DatabaseError::NotFound))
    ));
    let current = Feed::get(&db.pool, feed.user_id, feed.id).await.unwrap();
    assert!(current.last_error.is_none());
    assert!(current.last_fetched_at.is_none());

    Feed::delete(&db.pool, feed.user_id, feed.id).await.unwrap();
}
