use crate::{
    DatabaseConn,
    DatabasePool,
    models::local_user::{LocalUser, LocalUserUpdateForm},
    newtypes::UserId,
    schema::{self, local_instance},
};
use diesel::{Selectable, deserialize::Queryable, prelude::*};
use diesel_async::{AsyncConnection, RunQueryDsl};
use diesel_derive_enum::DbEnum;
use serde::{Deserialize, Serialize};
use wyrm_utils::{
    error::{ConflictError, WyrmError},
    result::WyrmResult,
};

#[derive(Clone, Copy, Debug, PartialEq, DbEnum, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "snake_case")]
#[ts(rename_all = "snake_case", export)]
pub enum RegistrationMode {
    /// Account registration is not allowed.
    Closed,
    /// Anyone can register.
    Open,
}

#[derive(Clone, Queryable, Selectable)]
#[diesel(table_name = schema::local_instance)]
#[diesel(check_for_backend(crate::Backend))]
pub struct LocalInstance {
    /// Whether this instance has been set up yet.
    /// True from the start on desktop, which is single-user and skips setup.
    pub is_setup: bool,
    /// Who can create an account. Closed by default.
    pub registration_mode: RegistrationMode,
    /// How often feeds are polled for new posts, in seconds.
    pub feed_poll_interval_secs: i32,
    /// Total timeout for a feed HTTP request, in seconds.
    pub http_timeout_secs: i32,
    /// Timeout for establishing the connection to a feed host, in seconds.
    pub http_connect_timeout_secs: i32,
    /// Number of times a failed feed request is retried.
    pub http_retries: i32,
    /// Custom `User-Agent` header sent when fetching feeds; `None` uses the
    /// default.
    pub http_user_agent: Option<String>,
    /// RSSHub instance base URL; `None` disables rsshub:// subscriptions.
    pub rsshub_instance: Option<String>,
    /// Minimum time between a user's manual refreshes, in seconds.
    pub manual_poll_interval_secs: i32,
    /// Lets feeds, icons and webhooks reach loopback and private networks.
    pub allow_private_addresses: bool,
    /// Whether accounts can sign in with a password. Only enforced while OIDC is configured.
    pub allow_password_login: bool,
    /// Whether the Fever API is served at `/fever/`. Off by default.
    pub fever_enabled: bool,
}

impl LocalInstance {
    pub async fn get(pool: &DatabasePool) -> WyrmResult<Self> {
        let mut conn = pool.get().await?;
        local_instance::table
            .select(LocalInstance::as_select())
            .first(&mut conn)
            .await
            .map_err(WyrmError::from)
    }

    pub async fn update(pool: &DatabasePool, form: LocalInstanceUpdateForm) -> WyrmResult<Self> {
        let mut conn = pool.get().await?;
        diesel::update(local_instance::table)
            .set(form)
            .returning(crate::connection::returning::<Self>())
            .get_result(&mut conn)
            .await
            .map_err(WyrmError::from)
    }

    /// Marks the instance as set up; false if it already was.
    pub async fn claim_setup(conn: &mut DatabaseConn) -> WyrmResult<bool> {
        let updated =
            diesel::update(local_instance::table.filter(local_instance::is_setup.eq(false)))
                .set(local_instance::is_setup.eq(true))
                .execute(conn)
                .await?;
        Ok(updated == 1)
    }

    /// Marks the instance as set up and gives the admin (user 1) their username and password,
    /// both or neither. Fails with a conflict if the instance is already set up.
    pub async fn complete_setup(
        pool: &DatabasePool,
        username: String,
        password_hash: String,
    ) -> WyrmResult<LocalUser> {
        let mut pool = pool.get().await?;
        let conn = &mut *pool;

        conn.transaction(async |conn| {
            if !Self::claim_setup(conn).await? {
                return Err(ConflictError::InstanceAlreadySetUp.into());
            }
            let form = LocalUserUpdateForm {
                username: Some(username),
                password_hash: Some(password_hash),
                oidc_subject: None,
                fever_api_key_hash: None,
            };
            LocalUser::update(conn, UserId(1), form).await
        })
        .await
    }
}

#[derive(AsChangeset)]
#[diesel(table_name = schema::local_instance)]
pub struct LocalInstanceUpdateForm {
    pub registration_mode: Option<RegistrationMode>,
    pub feed_poll_interval_secs: Option<i32>,
    pub manual_poll_interval_secs: Option<i32>,
    pub http_timeout_secs: Option<i32>,
    pub http_connect_timeout_secs: Option<i32>,
    pub http_retries: Option<i32>,
    pub http_user_agent: Option<Option<String>>,
    pub rsshub_instance: Option<Option<String>>,
    pub allow_private_addresses: Option<bool>,
    pub allow_password_login: Option<bool>,
    pub fever_enabled: Option<bool>,
}

#[cfg(all(test, feature = "postgres"))]
mod tests {
    use super::*;
    use crate::setup_test_db;

    /// A form that only changes the registration mode.
    fn registration_mode_form(mode: RegistrationMode) -> LocalInstanceUpdateForm {
        LocalInstanceUpdateForm {
            registration_mode: Some(mode),
            feed_poll_interval_secs: None,
            manual_poll_interval_secs: None,
            http_timeout_secs: None,
            http_connect_timeout_secs: None,
            http_retries: None,
            http_user_agent: None,
            rsshub_instance: None,
            allow_private_addresses: None,
            allow_password_login: None,
            fever_enabled: None,
        }
    }

    #[tokio::test]
    async fn update_round_trips_registration_mode() {
        let pool = setup_test_db().await;
        let original = LocalInstance::get(&pool)
            .await
            .expect("get should succeed")
            .registration_mode;

        for mode in [RegistrationMode::Open, RegistrationMode::Closed] {
            LocalInstance::update(&pool, registration_mode_form(mode))
                .await
                .expect("update should succeed");
            let stored = LocalInstance::get(&pool).await.expect("get should succeed");
            assert_eq!(stored.registration_mode, mode);
        }

        LocalInstance::update(&pool, registration_mode_form(original))
            .await
            .expect("should restore the original mode");
    }
}
