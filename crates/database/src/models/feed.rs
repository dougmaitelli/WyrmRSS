use crate::{
    DatabasePool,
    models::folder::Folder,
    newtypes::{FeedId, Filters, FolderId, UserId},
    schema::feeds,
};
use chrono::{DateTime, Utc};
use diesel::{
    Selectable,
    prelude::{Queryable, *},
};
use diesel_async::{AsyncConnection, RunQueryDsl};
use diesel_derive_enum::DbEnum;
use serde::{Deserialize, Serialize};
use wyrm_utils::{error::WyrmError, result::WyrmResult};

/// Controls how a feed's posts are displayed.
/// - `River`: posts show on the river (home view). Read/unread status is tracked.
/// - `FeedOnly`: posts don't show on the river. Only visible by navigating to the feed directly.
///   Read/unread status is tracked.
/// - `Radar`: posts don't show on the river. Visible by navigating to the feed directly, and on the
///   Radar section. Read/unread status is not tracked.
#[derive(Default, Clone, Debug, DbEnum, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case", export)]
pub enum DisplayMode {
    #[default]
    River,
    FeedOnly,
    Radar,
}

#[serde_with::skip_serializing_none]
#[derive(Debug, Clone, Serialize, Queryable, Selectable)]
#[diesel(table_name = crate::schema::feeds)]
#[diesel(check_for_backend(crate::Backend))]
#[derive(ts_rs::TS)]
#[ts(optional_fields, export)]
pub struct Feed {
    pub id: FeedId,
    /// User who owns this feed.
    #[serde(skip)]
    #[ts(skip)]
    pub user_id: UserId,
    /// Human-readable feed name shown in the UI.
    pub title: String,
    /// URL the feed is fetched from.
    pub url: String,
    /// Refresh interval in minutes; the feed is polled once this much time has
    /// elapsed since `last_fetched_at`.
    pub ttl: i32,
    /// Substrings that exclude a post when matched against its URL.
    // Rendered as the bare array so the wrapper stays invisible to the frontend.
    #[ts(type = "Array<string | null>")]
    pub filters: Filters,
    /// Timestamp of the last successful poll; `None` until the feed is first fetched.
    pub last_fetched_at: Option<DateTime<Utc>>,
    /// Timestamp the feed was added.
    pub created_at: DateTime<Utc>,
    /// Optional folder used to group and filter feeds.
    pub folder_id: Option<FolderId>,
    /// Whether the feed is paused (not polled by the worker).
    pub is_paused: bool,
    /// Dictates how posts from a feed are displayed.
    /// See the enum above.
    pub display_mode: DisplayMode,
    /// Curated error from the latest failed poll; cleared on success.
    pub last_error: Option<String>,
    /// HTTP ETag used to revalidate the feed response.
    #[serde(skip)]
    #[ts(skip)]
    pub etag: Option<String>,
    /// HTTP Last-Modified value used to revalidate the feed response.
    #[serde(skip)]
    #[ts(skip)]
    pub last_modified: Option<String>,
}

impl Feed {
    #[diesel::dsl::auto_type(no_type_alias)]
    pub(crate) fn owned(user_id: UserId) -> _ {
        feeds::table.filter(feeds::user_id.eq(user_id))
    }

    pub async fn get(pool: &DatabasePool, user_id: UserId, id: FeedId) -> WyrmResult<Self> {
        let mut conn = pool.get().await?;
        Self::owned(user_id)
            .find(id)
            .select(Feed::as_select())
            .first(&mut conn)
            .await
            .map_err(WyrmError::from)
    }

    /// Every user's feeds, for the background worker. Handlers use
    /// [`get_all_for_user`](Self::get_all_for_user).
    pub async fn get_all(pool: &DatabasePool) -> WyrmResult<Vec<Self>> {
        let mut conn = pool.get().await?;
        feeds::table
            .select(Self::as_select())
            .load(&mut conn)
            .await
            .map_err(WyrmError::from)
    }

    pub async fn get_all_for_user(pool: &DatabasePool, user_id: UserId) -> WyrmResult<Vec<Self>> {
        let mut conn = pool.get().await?;
        Self::owned(user_id)
            .select(Self::as_select())
            .load(&mut conn)
            .await
            .map_err(WyrmError::from)
    }
    pub async fn create(pool: &DatabasePool, mut form: FeedInsertForm) -> WyrmResult<Self> {
        let mut conn = pool.get().await?;
        let conn = &mut *conn;

        conn.transaction(async |conn| {
            // Folder name resolved to a FolderId.
            // Resolved inside the transaction so a failed feed insert can't
            // leave behind a newly created folder.
            let folder_id =
                Folder::resolve_name_on(conn, form.user_id, form.folder.take().as_deref()).await?;

            let feed = diesel::insert_into(feeds::table)
                .values((form, feeds::folder_id.eq(folder_id)))
                .returning(crate::connection::returning::<Feed>())
                .get_result(conn)
                .await?;

            Ok::<Feed, WyrmError>(feed)
        })
        .await
    }

    /// Applies the form's `Some` fields. With `expected_url`/`expected_filters` set
    /// (worker polls), it only updates if the feed's URL and filters still match,
    /// otherwise returns `NotFound`. E.g. the user edits a feed while a poll is in
    /// flight: the edit resets the fetch state and validators, and the late poll result
    /// is discarded instead of writing the old poll's fetch time, error or validators.
    pub async fn update(pool: &DatabasePool, mut form: FeedUpdateForm) -> WyrmResult<Self> {
        let mut conn = pool.get().await?;
        let conn = &mut *conn;

        conn.transaction(async |conn| {
            // Folder name resolved to a FolderId.
            let folder_id = match form.folder.take() {
                None => None,
                Some(folder) => {
                    Some(Folder::resolve_name_on(conn, form.user_id, folder.as_deref()).await?)
                }
            };

            let expected_url = form.expected_url.take();
            let expected_filters = form.expected_filters.take();

            let target = Self::owned(form.user_id).find(form.id);

            let mut query = diesel::update(target)
                .set((form, folder_id.map(|f| feeds::folder_id.eq(f))))
                .returning(crate::connection::returning::<Feed>())
                .into_boxed();

            if let Some(url) = expected_url {
                query = query.filter(feeds::url.eq(url));
            }

            if let Some(filters) = expected_filters {
                query = query.filter(feeds::filters.eq(filters));
            }

            let feed = query.get_result(conn).await?;

            Ok::<Feed, WyrmError>(feed)
        })
        .await
    }

    /// Clear validators for RSSHub feeds after the configured instance changes.
    pub async fn clear_rsshub_validators(pool: &DatabasePool) -> WyrmResult<()> {
        let mut conn = pool.get().await?;
        diesel::update(feeds::table.filter(feeds::url.like("rsshub://%")))
            .set((
                feeds::etag.eq(None::<String>),
                feeds::last_modified.eq(None::<String>),
            ))
            .execute(&mut conn)
            .await?;
        Ok(())
    }

    pub async fn delete(pool: &DatabasePool, user_id: UserId, id: FeedId) -> WyrmResult<Self> {
        let mut conn = pool.get().await?;
        diesel::delete(Self::owned(user_id).find(id))
            .returning(crate::connection::returning::<Self>())
            .get_result(&mut conn)
            .await
            .map_err(WyrmError::from)
    }

    pub fn is_due(&self) -> bool {
        match self.last_fetched_at {
            None => true,
            Some(last_fetched_at) => {
                let elapsed = Utc::now() - last_fetched_at;
                elapsed.num_minutes() >= self.ttl as i64
            }
        }
    }
}

#[derive(Insertable)]
#[diesel(table_name = crate::schema::feeds)]
#[diesel(check_for_backend(crate::Backend))]
pub struct FeedInsertForm {
    pub user_id: UserId,
    pub title: String,
    pub url: String,
    pub ttl: i32,
    /// Name of the folder to place the feed in;
    /// Skips insertion here since callers (frontend) always sends
    /// a folder name, however feed insertion requires a FolderId.
    /// This resolution folder name <> FolderId happens inside the
    /// create transaction.
    #[diesel(skip_insertion)]
    pub folder: Option<String>,
    pub filters: Option<Filters>,
    pub display_mode: DisplayMode,
}

#[derive(Identifiable, AsChangeset)]
#[diesel(table_name = crate::schema::feeds)]
#[diesel(check_for_backend(crate::Backend))]
pub struct FeedUpdateForm {
    pub id: FeedId,
    #[diesel(skip_update)]
    pub user_id: UserId,
    pub title: Option<String>,
    pub url: Option<String>,
    pub ttl: Option<i32>,
    /// Double `Option` for the nullable column:
    /// `None` leaves the folder untouched (e.g. a title-only edit);
    /// `Some(None)` or a blank name clears it;
    /// `Some(Some(name))` assigns it, resolved inside the update transaction
    /// (creating the folder if the name is new).
    /// Skips the update for the same reason [`FeedInsertForm::folder`] skips
    /// insertion: this is a name, not the `folder_id` the column needs.
    #[diesel(skip_update)]
    pub folder: Option<Option<String>>,
    pub filters: Option<Filters>,
    pub is_paused: Option<bool>,
    pub display_mode: Option<DisplayMode>,
    /// `Some(None)` clears it; the update handler does this for both
    /// when the URL changes, so the new URL is polled right away.
    pub last_fetched_at: Option<Option<DateTime<Utc>>>,
    pub last_error: Option<Option<String>>,
    /// `Some(None)` clears the ETag; `None` leaves it untouched.
    pub etag: Option<Option<String>>,
    /// `Some(None)` clears Last-Modified; `None` leaves it untouched.
    pub last_modified: Option<Option<String>>,
    /// Only apply when the feed's URL still matches; set by the worker so a poll
    /// of a URL that has since been changed is discarded.
    #[diesel(skip_update)]
    pub expected_url: Option<String>,
    /// Only apply when the feed's fitlers still match; set by the worker so a poll
    /// of a feed whose filters have since been changed is discarded.
    #[diesel(skip_update)]
    pub expected_filters: Option<Filters>,
}

impl FeedUpdateForm {
    /// Built by the feed worker after each poll: success bumps `last_fetched_at`
    /// and clears the error; failure keeps the last good fetch time and stores the message.
    pub fn from_poll_result<T>(feed: &Feed, result: &WyrmResult<T>) -> Self {
        Self {
            id: feed.id,
            user_id: feed.user_id,
            title: None,
            url: None,
            ttl: None,
            folder: None,
            filters: None,
            is_paused: None,
            display_mode: None,
            last_fetched_at: result.is_ok().then(|| Some(Utc::now())),
            last_error: Some(result.as_ref().err().map(WyrmError::fetch_error)),
            etag: None,
            last_modified: None,
            expected_url: Some(feed.url.clone()),
            expected_filters: Some(feed.filters.clone()),
        }
    }
}

/// Test helper: inserts a feed with a unique url and returns the `Feed`. Lives
/// here (with the `Feed` model) and is shared with the post tests via
/// `#[macro_use]` on this module in `models/mod.rs`. Delete the feed to clean
/// up (the cascade removes any posts attached to it).
#[cfg(all(test, feature = "postgres"))]
pub(crate) static TEST_FEED_URL_COUNTER: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[cfg(all(test, feature = "postgres"))]
macro_rules! test_feed {
    ($pool:expr) => {
        $crate::models::feed::Feed::create(
            $pool,
            $crate::models::feed::FeedInsertForm {
                title: "test feed".to_string(),
                // Counter avoids collision (feeds created with the same nanoseconds) by concurrent
                // tests.
                url: format!(
                    "https://example.com/feed/{}-{}",
                    chrono::Utc::now()
                        .timestamp_nanos_opt()
                        .expect("timestamp in range"),
                    $crate::models::feed::TEST_FEED_URL_COUNTER
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                ),
                ttl: 60,
                user_id: $crate::newtypes::UserId(1),
                folder: None,
                filters: None,
                display_mode: Default::default(),
            },
        )
        .await
        .expect("should create test feed")
    };
}

#[cfg(all(test, feature = "postgres"))]
mod tests {
    use super::*;
    use crate::{models::folder::Folder, setup_test_db};

    #[tokio::test]
    async fn create_then_get_roundtrips() {
        let pool = setup_test_db().await;
        let created = test_feed!(&pool);

        let got = Feed::get(&pool, created.user_id, created.id)
            .await
            .expect("get should succeed");
        assert_eq!(got.id, created.id);
        assert_eq!(got.url, created.url);
        assert_eq!(got.ttl, created.ttl);

        Feed::delete(&pool, created.user_id, created.id)
            .await
            .expect("should delete feed");
    }

    #[tokio::test]
    async fn update_changes_given_fields() {
        let pool = setup_test_db().await;
        let feed = test_feed!(&pool);
        // Pre-created so the name below resolves to a known id we can assert
        // against and clean up.
        let folder = Folder::resolve_or_create(&pool, UserId(1), "feed update test")
            .await
            .expect("should create folder");

        let updated = Feed::update(
            &pool,
            FeedUpdateForm {
                id: feed.id,
                user_id: feed.user_id,
                title: Some("Renamed".to_string()),
                url: None,
                ttl: Some(120),
                folder: Some(Some(folder.name.clone())),
                filters: None,
                expected_filters: None,
                is_paused: Some(true),
                last_fetched_at: None,
                last_error: None,
                etag: None,
                last_modified: None,
                expected_url: None,
                display_mode: None,
            },
        )
        .await
        .expect("update should succeed");

        assert_eq!(updated.title, "Renamed");
        assert_eq!(updated.ttl, 120);
        assert_eq!(updated.folder_id, Some(folder.id));
        assert!(updated.is_paused);
        // A `None` field is left unchanged.
        assert_eq!(updated.url, feed.url);

        Feed::delete(&pool, feed.user_id, feed.id)
            .await
            .expect("should delete feed");
        Folder::delete(&pool, UserId(1), folder.id)
            .await
            .expect("should delete folder");
    }

    #[tokio::test]
    async fn delete_returns_and_removes_feed() {
        let pool = setup_test_db().await;
        let feed = test_feed!(&pool);

        let deleted = Feed::delete(&pool, feed.user_id, feed.id)
            .await
            .expect("delete should succeed");
        assert_eq!(deleted.id, feed.id);
        assert!(Feed::get(&pool, feed.user_id, feed.id).await.is_err());
    }

    #[tokio::test]
    async fn get_all_includes_created_feed() {
        let pool = setup_test_db().await;
        let feed = test_feed!(&pool);

        let all = Feed::get_all(&pool).await.expect("get_all should succeed");
        assert!(all.iter().any(|f| f.id == feed.id));

        Feed::delete(&pool, feed.user_id, feed.id)
            .await
            .expect("should delete feed");
    }

    #[tokio::test]
    async fn clear_rsshub_validators_leaves_other_feeds_alone() {
        let pool = setup_test_db().await;
        let https_feed = test_feed!(&pool);
        let rsshub_feed = Feed::create(
            &pool,
            FeedInsertForm {
                title: "rsshub test feed".to_string(),
                url: format!(
                    "rsshub://test/{}",
                    Utc::now()
                        .timestamp_nanos_opt()
                        .expect("timestamp in range")
                ),
                ttl: 60,
                user_id: UserId(1),
                folder: None,
                filters: None,
                display_mode: Default::default(),
            },
        )
        .await
        .expect("should create rsshub feed");

        for feed in [&https_feed, &rsshub_feed] {
            let mut form = FeedUpdateForm::from_poll_result(feed, &Ok(()));
            form.etag = Some(Some("\"v1\"".into()));
            Feed::update(&pool, form)
                .await
                .expect("should store validators");
        }

        Feed::clear_rsshub_validators(&pool)
            .await
            .expect("clear should succeed");

        let https_feed = Feed::get(&pool, https_feed.user_id, https_feed.id)
            .await
            .expect("should get");
        let rsshub_feed = Feed::get(&pool, rsshub_feed.user_id, rsshub_feed.id)
            .await
            .expect("should get");
        assert_eq!(https_feed.etag.as_deref(), Some("\"v1\""));
        assert!(rsshub_feed.etag.is_none());

        for feed in [https_feed, rsshub_feed] {
            Feed::delete(&pool, feed.user_id, feed.id)
                .await
                .expect("should delete feed");
        }
    }
}
