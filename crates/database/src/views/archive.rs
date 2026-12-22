use crate::{
    DatabasePool,
    models::{
        archive::{PostArchive, PostArchiveInsertForm},
        feed::Feed,
        post::Post,
    },
    newtypes::{PostId, UserId},
    schema::post_archive,
    utils::pagination::{PagedResponse, PaginationCursor},
    views::post::PostOrder,
};
use diesel::prelude::*;
use diesel_async::RunQueryDsl;
use wyrm_utils::{
    error::{ConflictError, WyrmError},
    result::WyrmResult,
};

#[derive(Default)]
pub struct PostArchiveQuery {
    pub search: Option<String>,
    pub order: Option<PostOrder>,
    pub cursor: Option<PaginationCursor>,
}

impl PostArchiveQuery {
    pub async fn list(
        self,
        pool: &DatabasePool,
        user_id: UserId,
        page_size: i32,
    ) -> WyrmResult<PagedResponse<Vec<PostArchive>>> {
        let mut conn = pool.get().await?;

        let cursor = self.cursor.as_ref().and_then(|c| c.decode());

        let order = self.order.unwrap_or_default();

        let mut query = PostArchive::owned(user_id)
            .select(PostArchive::as_select())
            .limit(page_size as i64 + 1)
            .into_boxed();

        query = match order {
            PostOrder::Newest => {
                query.order((post_archive::archived_at.desc(), post_archive::id.desc()))
            }
            PostOrder::Oldest => {
                query.order((post_archive::archived_at.asc(), post_archive::id.asc()))
            }
        };

        if let Some(search) = self.search {
            query = filter_search!(
                conn,
                query,
                post_archive::title,
                post_archive::description,
                search
            );
        }

        if let Some((timestamp, post_id)) = cursor {
            query = match order {
                PostOrder::Newest => query.filter(
                    post_archive::archived_at
                        .lt(timestamp)
                        .or(post_archive::archived_at
                            .eq(timestamp)
                            .and(post_archive::id.lt(post_id))),
                ),
                PostOrder::Oldest => query.filter(
                    post_archive::archived_at
                        .gt(timestamp)
                        .or(post_archive::archived_at
                            .eq(timestamp)
                            .and(post_archive::id.gt(post_id))),
                ),
            };
        }

        let mut items: Vec<PostArchive> = query.load(&mut conn).await.map_err(WyrmError::from)?;
        let next_page = if items.len() > page_size as usize {
            items.truncate(page_size as usize);
            items
                .last()
                .map(|p| PaginationCursor::encode(p.archived_at, p.id.0))
        } else {
            None
        };

        Ok(PagedResponse { items, next_page })
    }
}

pub async fn get_post_archive_insert_form(
    pool: &DatabasePool,
    user_id: UserId,
    post_id: PostId,
) -> WyrmResult<PostArchiveInsertForm> {
    use crate::schema::{feeds, posts};

    let mut conn = pool.get().await?;

    // Only the owner of the post's feed can archive it.
    let post: Post = posts::table
        .find(post_id)
        .filter(posts::feed_id.eq_any(Feed::owned(user_id).select(feeds::id)))
        .select(Post::as_select())
        .first(&mut conn)
        .await
        .map_err(WyrmError::from)?;

    if post.is_archived {
        return Err(ConflictError::PostAlreadyArchived.into());
    }

    Ok((post, user_id).into())
}
