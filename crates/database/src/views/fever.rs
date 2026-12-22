//! Queries for the Fever API, named after the Fever response keys.

use crate::{
    DatabasePool,
    models::{
        feed::{DisplayMode, Feed},
        feed_icon::FeedIcon,
        post::Post,
    },
    newtypes::{FeedId, FolderId, PostId, UserId},
    schema::{feed_icons, feeds, posts},
};
use chrono::{DateTime, Utc};
use diesel::prelude::*;
use diesel_async::RunQueryDsl;
use wyrm_utils::{error::WyrmError, result::WyrmResult};

/// Fever returns at most this many items per `items` request.
const ITEMS_PAGE_SIZE: i64 = 50;

/// Which page of posts [`items`] returns.
pub enum FeverItemsFilter {
    /// Posts after this ID, oldest first. 0 starts at the oldest post.
    SinceId(PostId),
    /// Posts before this ID, newest first. `None` starts at the newest post.
    MaxId(Option<PostId>),
    /// These posts, Radar included, so bookmarked Radar posts can be fetched.
    WithIds(Vec<PostId>),
}

/// IDs of all feeds that aren't in Radar mode.
#[diesel::dsl::auto_type(no_type_alias)]
fn non_radar_feed_ids() -> _ {
    let radar: DisplayMode = DisplayMode::Radar;
    feeds::table
        .filter(feeds::display_mode.ne(radar))
        .select(feeds::id)
}

/// items: one page of the user's posts, Radar feeds excluded except through `WithIds`.
pub async fn items(
    pool: &DatabasePool,
    user_id: UserId,
    filter: FeverItemsFilter,
) -> WyrmResult<Vec<Post>> {
    let mut conn = pool.get().await?;
    let query = Post::owned(user_id)
        .select(Post::as_select())
        .limit(ITEMS_PAGE_SIZE)
        .into_boxed();

    let query = match filter {
        FeverItemsFilter::SinceId(since_id) => query
            .filter(posts::feed_id.eq_any(non_radar_feed_ids()))
            .filter(posts::id.gt(since_id))
            .order(posts::id.asc()),
        FeverItemsFilter::MaxId(max_id) => {
            let query = query
                .filter(posts::feed_id.eq_any(non_radar_feed_ids()))
                .order(posts::id.desc());
            match max_id {
                Some(max_id) => query.filter(posts::id.lt(max_id)),
                None => query,
            }
        }
        FeverItemsFilter::WithIds(ids) => {
            query.filter(posts::id.eq_any(ids)).order(posts::id.asc())
        }
    };

    query.load(&mut conn).await.map_err(WyrmError::from)
}

/// total_items: how many posts the user has outside Radar feeds.
pub async fn total_items(pool: &DatabasePool, user_id: UserId) -> WyrmResult<i64> {
    let mut conn = pool.get().await?;
    Post::owned(user_id)
        .filter(posts::feed_id.eq_any(non_radar_feed_ids()))
        .count()
        .get_result(&mut conn)
        .await
        .map_err(WyrmError::from)
}

/// mark=item as=read|unread. Radar posts are skipped, they don't track read state.
pub async fn set_item_read(
    pool: &DatabasePool,
    user_id: UserId,
    post_id: PostId,
    is_read: bool,
) -> WyrmResult<()> {
    let mut conn = pool.get().await?;
    diesel::update(Post::owned(user_id))
        .filter(posts::id.eq(post_id))
        .filter(posts::feed_id.eq_any(non_radar_feed_ids()))
        .set(posts::is_read.eq(is_read))
        .execute(&mut conn)
        .await?;
    Ok(())
}

/// mark=item as=saved|unsaved
pub async fn set_item_saved(
    pool: &DatabasePool,
    user_id: UserId,
    post_id: PostId,
    saved: bool,
) -> WyrmResult<()> {
    let mut conn = pool.get().await?;
    diesel::update(Post::owned(user_id))
        .filter(posts::id.eq(post_id))
        .set(posts::bookmarked.eq(saved))
        .execute(&mut conn)
        .await?;
    Ok(())
}

/// mark=feed as=read: the feed's unread posts added before `before`.
pub async fn mark_feed_read(
    pool: &DatabasePool,
    user_id: UserId,
    feed_id: FeedId,
    before: DateTime<Utc>,
) -> WyrmResult<()> {
    let mut conn = pool.get().await?;
    diesel::update(Post::owned(user_id))
        .filter(posts::feed_id.eq(feed_id))
        .filter(posts::feed_id.eq_any(non_radar_feed_ids()))
        .filter(posts::is_read.eq(false))
        .filter(posts::created_at.lt(before))
        .set(posts::is_read.eq(true))
        .execute(&mut conn)
        .await?;
    Ok(())
}

/// mark=group as=read: unread posts added before `before` in a folder's non-Radar feeds,
/// or in all of them for group 0.
pub async fn mark_group_read(
    pool: &DatabasePool,
    user_id: UserId,
    folder_id: Option<FolderId>,
    before: DateTime<Utc>,
) -> WyrmResult<()> {
    let mut conn = pool.get().await?;
    let mut query = diesel::update(Post::owned(user_id))
        .filter(posts::is_read.eq(false))
        .filter(posts::created_at.lt(before))
        .set(posts::is_read.eq(true))
        .into_boxed();
    let feed_ids = non_radar_feed_ids();
    query = match folder_id {
        Some(id) => query.filter(posts::feed_id.eq_any(feed_ids.filter(feeds::folder_id.eq(id)))),
        None => query.filter(posts::feed_id.eq_any(feed_ids)),
    };
    query.execute(&mut conn).await?;
    Ok(())
}

/// last_refreshed_on_time: the newest successful fetch across the user's feeds, or None if
/// none was fetched yet.
pub async fn last_refreshed_on_time(
    pool: &DatabasePool,
    user_id: UserId,
) -> WyrmResult<Option<DateTime<Utc>>> {
    let mut conn = pool.get().await?;
    let newest = Feed::owned(user_id)
        .filter(feeds::last_fetched_at.is_not_null())
        .select(feeds::last_fetched_at)
        .order(feeds::last_fetched_at.desc())
        .first::<Option<DateTime<Utc>>>(&mut conn)
        .await
        .optional()
        .map_err(WyrmError::from)?;
    Ok(newest.flatten())
}

/// feeds and feeds_groups: the user's feeds minus Radar feeds. Fever clients have no Radar
/// section, so those feeds would mix in with the regular ones as noise.
pub async fn feeds(pool: &DatabasePool, user_id: UserId) -> WyrmResult<Vec<Feed>> {
    let mut conn = pool.get().await?;
    Feed::owned(user_id)
        .filter(feeds::display_mode.ne(DisplayMode::Radar))
        .select(Feed::as_select())
        .load(&mut conn)
        .await
        .map_err(WyrmError::from)
}

/// favicons: icons of the user's non-Radar feeds, skipping feeds where none was found.
pub async fn favicons(pool: &DatabasePool, user_id: UserId) -> WyrmResult<Vec<FeedIcon>> {
    let mut conn = pool.get().await?;
    FeedIcon::owned(user_id)
        .filter(feed_icons::feed_id.eq_any(non_radar_feed_ids()))
        .filter(feed_icons::data.is_not_null())
        .select(FeedIcon::as_select())
        .load(&mut conn)
        .await
        .map_err(WyrmError::from)
}

/// unread_item_ids: IDs of the user's unread posts, excluding Radar feeds (they don't track
/// read state).
pub async fn unread_item_ids(pool: &DatabasePool, user_id: UserId) -> WyrmResult<Vec<PostId>> {
    let mut conn = pool.get().await?;
    Post::owned(user_id)
        .filter(posts::is_read.eq(false))
        .filter(posts::feed_id.eq_any(non_radar_feed_ids()))
        .select(posts::id)
        .load(&mut conn)
        .await
        .map_err(WyrmError::from)
}

/// saved_item_ids: IDs of the user's Read Later posts, from all display modes.
pub async fn saved_item_ids(pool: &DatabasePool, user_id: UserId) -> WyrmResult<Vec<PostId>> {
    let mut conn = pool.get().await?;
    Post::owned(user_id)
        .filter(posts::bookmarked.eq(true))
        .select(posts::id)
        .load(&mut conn)
        .await
        .map_err(WyrmError::from)
}

#[cfg(all(test, feature = "postgres"))]
mod tests {
    use super::*;
    use crate::{models::feed_icon::FeedIconInsertForm, setup_test_db};

    /// Test feeds belong to the seeded admin. The database is shared with other tests,
    /// so assertions only look at rows the test created.
    const ADMIN_ID: UserId = UserId(1);

    async fn radar_feed(pool: &DatabasePool) -> Feed {
        let feed = test_feed!(pool);
        let mut conn = pool.get().await.expect("should get conn");
        diesel::update(feeds::table.find(feed.id))
            .set(feeds::display_mode.eq(DisplayMode::Radar))
            .returning(crate::connection::returning::<Feed>())
            .get_result(&mut conn)
            .await
            .expect("should switch feed to Radar")
    }

    async fn reload(pool: &DatabasePool, post_id: PostId) -> Post {
        Post::get(pool, ADMIN_ID, post_id)
            .await
            .expect("should get post")
    }

    async fn store_icon(pool: &DatabasePool, feed_id: FeedId, data: Option<Vec<u8>>) {
        let content_type = data.as_ref().map(|_| "image/png".to_string());
        FeedIcon::create(
            pool,
            FeedIconInsertForm {
                feed_id,
                data,
                content_type,
            },
        )
        .await
        .expect("should store icon");
    }

    #[tokio::test]
    async fn radar_posts_are_hidden_unless_saved_or_asked_for() {
        let pool = setup_test_db().await;
        let river = test_feed!(&pool);
        let radar = radar_feed(&pool).await;
        let river_post = test_post!(&pool, river.id);
        let radar_post = test_post!(&pool, radar.id);
        set_item_saved(&pool, ADMIN_ID, radar_post.id, true)
            .await
            .expect("should save post");

        let feed_ids: Vec<FeedId> = feeds(&pool, ADMIN_ID)
            .await
            .expect("should list feeds")
            .into_iter()
            .map(|feed| feed.id)
            .collect();
        assert!(feed_ids.contains(&river.id));
        assert!(!feed_ids.contains(&radar.id));

        let unread = unread_item_ids(&pool, ADMIN_ID)
            .await
            .expect("should list unread ids");
        assert!(unread.contains(&river_post.id));
        assert!(!unread.contains(&radar_post.id));

        let since = FeverItemsFilter::SinceId(PostId(river_post.id.0 - 1));
        let page: Vec<PostId> = items(&pool, ADMIN_ID, since)
            .await
            .expect("should list items")
            .into_iter()
            .map(|post| post.id)
            .collect();
        assert!(page.contains(&river_post.id));
        assert!(!page.contains(&radar_post.id));

        let requested = items(
            &pool,
            ADMIN_ID,
            FeverItemsFilter::WithIds(vec![radar_post.id]),
        )
        .await
        .expect("should list items");
        assert_eq!(requested.len(), 1);
        assert_eq!(requested[0].id, radar_post.id);

        let saved = saved_item_ids(&pool, ADMIN_ID)
            .await
            .expect("should list saved ids");
        assert!(saved.contains(&radar_post.id));

        Feed::delete(&pool, ADMIN_ID, river.id)
            .await
            .expect("should delete feed");
        Feed::delete(&pool, ADMIN_ID, radar.id)
            .await
            .expect("should delete feed");
    }

    #[tokio::test]
    async fn set_item_read_skips_radar_posts() {
        let pool = setup_test_db().await;
        let river = test_feed!(&pool);
        let radar = radar_feed(&pool).await;
        let river_post = test_post!(&pool, river.id);
        let radar_post = test_post!(&pool, radar.id);

        for post_id in [river_post.id, radar_post.id] {
            set_item_read(&pool, ADMIN_ID, post_id, true)
                .await
                .expect("should mark post read");
        }
        assert!(reload(&pool, river_post.id).await.is_read);
        assert!(!reload(&pool, radar_post.id).await.is_read);

        Feed::delete(&pool, ADMIN_ID, river.id)
            .await
            .expect("should delete feed");
        Feed::delete(&pool, ADMIN_ID, radar.id)
            .await
            .expect("should delete feed");
    }

    #[tokio::test]
    async fn mark_feed_read_only_marks_posts_added_before() {
        let pool = setup_test_db().await;
        let feed = test_feed!(&pool);
        let older = test_post!(&pool, feed.id);
        let newer = test_post!(&pool, feed.id);

        mark_feed_read(&pool, ADMIN_ID, feed.id, newer.created_at)
            .await
            .expect("should mark feed read");
        assert!(reload(&pool, older.id).await.is_read);
        assert!(!reload(&pool, newer.id).await.is_read);

        Feed::delete(&pool, ADMIN_ID, feed.id)
            .await
            .expect("should delete feed");
    }

    #[tokio::test]
    async fn favicons_skip_radar_feeds_and_missing_icons() {
        let pool = setup_test_db().await;
        let with_icon = test_feed!(&pool);
        let without_icon = test_feed!(&pool);
        let radar = radar_feed(&pool).await;
        store_icon(&pool, with_icon.id, Some(vec![1])).await;
        store_icon(&pool, without_icon.id, None).await;
        store_icon(&pool, radar.id, Some(vec![1])).await;

        let icon_feed_ids: Vec<FeedId> = favicons(&pool, ADMIN_ID)
            .await
            .expect("should list favicons")
            .into_iter()
            .map(|icon| icon.feed_id)
            .collect();
        assert!(icon_feed_ids.contains(&with_icon.id));
        assert!(!icon_feed_ids.contains(&without_icon.id));
        assert!(!icon_feed_ids.contains(&radar.id));

        for feed_id in [with_icon.id, without_icon.id, radar.id] {
            Feed::delete(&pool, ADMIN_ID, feed_id)
                .await
                .expect("should delete feed");
        }
    }
}
