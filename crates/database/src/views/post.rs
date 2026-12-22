use crate::{
    DatabasePool,
    models::{feed::DisplayMode, post::Post},
    newtypes::{FeedId, FolderId, UserId},
    schema::{feeds, posts},
    utils::pagination::{PagedResponse, PaginationCursor},
};
use diesel::prelude::*;
use diesel_async::RunQueryDsl;
use serde::Deserialize;
use wyrm_utils::{error::WyrmError, result::WyrmResult};

#[derive(Clone, Copy, Deserialize, Default, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case", export)]
pub enum PostOrder {
    #[default]
    Newest,
    Oldest,
}

/// Filters for a cursor-paginated post list, newest first unless `order` says otherwise.
/// With no `feed_id`, `folder_id`, `search` or `bookmarked`, only River-mode feeds are included.
/// With `folder_id`, all non-Radar feeds in that folder are included.
/// Both filters combine (AND) when set together.
#[derive(Default)]
pub struct PostQuery {
    /// Restrict to a single feed.
    pub feed_id: Option<FeedId>,
    /// Restrict to feeds in this folder.
    pub folder_id: Option<FolderId>,
    /// `Some(true)` returns only bookmarked posts.
    pub bookmarked: Option<bool>,
    /// `Some(true)` returns only unread posts.
    pub unread_only: Option<bool>,
    /// Case-insensitive substring match on title or description.
    pub search: Option<String>,
    /// Order to list posts by.
    pub order: Option<PostOrder>,
    /// Resume after this cursor from a previous page.
    pub cursor: Option<PaginationCursor>,
}

impl PostQuery {
    pub async fn list(
        self,
        pool: &DatabasePool,
        user_id: UserId,
        page_size: i32,
    ) -> WyrmResult<PagedResponse<Vec<Post>>> {
        let mut conn = pool.get().await?;

        let cursor = self.cursor.as_ref().and_then(|c| c.decode());

        let order = self.order.unwrap_or_default();

        let mut query = Post::owned(user_id)
            .select(Post::as_select())
            .limit(page_size as i64 + 1)
            .into_boxed();

        query = match order {
            PostOrder::Newest => query.order((posts::created_at.desc(), posts::id.desc())),
            PostOrder::Oldest => query.order((posts::created_at.asc(), posts::id.asc())),
        };

        if let Some(feed_id) = self.feed_id {
            query = query.filter(posts::feed_id.eq(feed_id));
        }

        if let Some(folder_id) = self.folder_id {
            query = query.filter(
                posts::feed_id.eq_any(
                    feeds::table
                        .filter(feeds::folder_id.eq(folder_id))
                        .filter(feeds::display_mode.ne(DisplayMode::Radar))
                        .select(feeds::id),
                ),
            );
        } else if self.feed_id.is_none() && self.search.is_none() && self.bookmarked != Some(true) {
            // Default River view; searches and Read Later include all display modes.
            query = query.filter(
                posts::feed_id.eq_any(
                    feeds::table
                        .filter(feeds::display_mode.eq(DisplayMode::River))
                        .select(feeds::id),
                ),
            );
        }

        if let Some(search) = self.search {
            query = filter_search!(conn, query, posts::title, posts::description, search);
        }

        if self.bookmarked == Some(true) {
            query = query.filter(posts::bookmarked.eq(true));
        }

        if self.unread_only == Some(true) {
            query = query.filter(posts::is_read.eq(false));
        }

        if let Some((timestamp, post_id)) = cursor {
            query = match order {
                PostOrder::Newest => query.filter(
                    posts::created_at
                        .lt(timestamp)
                        .or(posts::created_at.eq(timestamp).and(posts::id.lt(post_id))),
                ),
                PostOrder::Oldest => query.filter(
                    posts::created_at
                        .gt(timestamp)
                        .or(posts::created_at.eq(timestamp).and(posts::id.gt(post_id))),
                ),
            };
        }

        let mut items: Vec<Post> = query.load(&mut conn).await.map_err(WyrmError::from)?;
        let next_page = if items.len() > page_size as usize {
            items.truncate(page_size as usize);
            items
                .last()
                .map(|p| PaginationCursor::encode(p.created_at, p.id.0))
        } else {
            None
        };

        Ok(PagedResponse { items, next_page })
    }
}

#[cfg(all(test, feature = "postgres"))]
mod tests {
    use super::*;
    use crate::{models::feed::Feed, newtypes::PostId, setup_test_db};
    use chrono::{Duration, Utc};

    /// Follows `next_page` two posts at a time and returns every post id in the feed.
    async fn list_all_pages(pool: &DatabasePool, feed: &Feed, order: PostOrder) -> Vec<PostId> {
        let mut ids = Vec::new();
        let mut cursor = None;
        loop {
            let page = PostQuery {
                feed_id: Some(feed.id),
                order: Some(order),
                cursor,
                ..Default::default()
            }
            .list(pool, feed.user_id, 2)
            .await
            .expect("should list posts");
            ids.extend(page.items.iter().map(|post| post.id));
            match page.next_page {
                Some(next_page) => cursor = Some(next_page),
                None => return ids,
            }
        }
    }

    #[tokio::test]
    async fn list_pages_in_both_orders() {
        let pool = setup_test_db().await;
        let feed = test_feed!(&pool);

        // The second and third posts share a timestamp, so their ids decide the order.
        let base = Utc::now() - Duration::days(1);
        let mut oldest_first = Vec::new();
        for seconds in [0, 1, 1, 2, 3] {
            let id = test_post!(&pool, feed.id).id;
            let mut conn = pool.get().await.expect("should get conn");
            diesel::update(posts::table.find(id))
                .set(posts::created_at.eq(base + Duration::seconds(seconds)))
                .execute(&mut conn)
                .await
                .expect("should set created_at");
            oldest_first.push(id);
        }
        let mut newest_first = oldest_first.clone();
        newest_first.reverse();

        assert_eq!(
            list_all_pages(&pool, &feed, PostOrder::Oldest).await,
            oldest_first
        );
        assert_eq!(
            list_all_pages(&pool, &feed, PostOrder::Newest).await,
            newest_first
        );

        Feed::delete(&pool, feed.user_id, feed.id)
            .await
            .expect("should delete feed");
    }
}
