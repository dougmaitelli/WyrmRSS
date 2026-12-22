// @generated automatically by Diesel CLI.

diesel::table! {
    expired_posts (feed_id, url) {
        feed_id -> Integer,
        url -> Text,
        expired_at -> TimestamptzSqlite,
    }
}

diesel::table! {
    feed_icons (feed_id) {
        feed_id -> Integer,
        data -> Nullable<Binary>,
        content_type -> Nullable<Text>,
        checked_at -> TimestamptzSqlite,
    }
}

diesel::table! {
    feed_webhooks (feed_id, webhook_id) {
        feed_id -> Integer,
        webhook_id -> Integer,
    }
}

diesel::table! {
    use diesel::sql_types::*;
    use crate::models::feed::DisplayModeMapping;
    use crate::newtypes::FiltersSql;

    feeds (id) {
        id -> Integer,
        title -> Text,
        url -> Text,
        ttl -> Integer,
        filters -> FiltersSql,
        last_fetched_at -> Nullable<TimestamptzSqlite>,
        created_at -> TimestamptzSqlite,
        folder_id -> Nullable<Integer>,
        is_paused -> Bool,
        display_mode -> DisplayModeMapping,
        last_error -> Nullable<Text>,
        etag -> Nullable<Text>,
        last_modified -> Nullable<Text>,
        user_id -> Integer,
    }
}

diesel::table! {
    folders (id) {
        id -> Integer,
        name -> Text,
        user_id -> Integer,
    }
}

diesel::table! {
    use diesel::sql_types::*;
    use crate::models::host_credential::HostCredentialKindMapping;

    host_credentials (id) {
        id -> Integer,
        host -> Text,
        kind -> HostCredentialKindMapping,
        name -> Text,
        secret -> Text,
        created_at -> TimestamptzSqlite,
        user_id -> Integer,
    }
}

diesel::table! {
    use diesel::sql_types::*;
    use crate::models::instance::RegistrationModeMapping;

    local_instance (is_singleton) {
        is_singleton -> Bool,
        is_setup -> Bool,
        registration_mode -> RegistrationModeMapping,
        feed_poll_interval_secs -> Integer,
        http_timeout_secs -> Integer,
        http_connect_timeout_secs -> Integer,
        http_retries -> Integer,
        http_user_agent -> Nullable<Text>,
        rsshub_instance -> Nullable<Text>,
        manual_poll_interval_secs -> Integer,
        allow_private_addresses -> Bool,
        allow_password_login -> Bool,
        fever_enabled -> Bool,
    }
}

diesel::table! {
    local_users (id) {
        id -> Integer,
        username -> Text,
        password_hash -> Nullable<Text>,
        oidc_subject -> Nullable<Text>,
        is_admin -> Bool,
        created_at -> TimestamptzSqlite,
        last_manual_poll_at -> Nullable<TimestamptzSqlite>,
        fever_api_key_hash -> Nullable<Text>,
    }
}

diesel::table! {
    post_archive (id) {
        id -> Integer,
        title -> Nullable<Text>,
        url -> Nullable<Text>,
        authors -> Nullable<Text>,
        published_at -> TimestamptzSqlite,
        description -> Nullable<Text>,
        content -> Nullable<Text>,
        archived_at -> TimestamptzSqlite,
        user_id -> Integer,
    }
}

diesel::table! {
    posts (id) {
        id -> Integer,
        feed_id -> Integer,
        title -> Nullable<Text>,
        url -> Nullable<Text>,
        authors -> Nullable<Text>,
        published_at -> TimestamptzSqlite,
        updated_at -> Nullable<TimestamptzSqlite>,
        description -> Nullable<Text>,
        content -> Nullable<Text>,
        bookmarked -> Bool,
        is_read -> Bool,
        is_archived -> Bool,
        created_at -> TimestamptzSqlite,
        thumbnail_url -> Nullable<Text>,
    }
}

diesel::table! {
    use diesel::sql_types::*;
    use crate::models::session::AuthMethodMapping;

    sessions (token_hash) {
        token_hash -> Text,
        expires_at -> TimestamptzSqlite,
        last_seen_at -> TimestamptzSqlite,
        user_id -> Integer,
        auth_method -> AuthMethodMapping,
        created_at -> TimestamptzSqlite,
    }
}

diesel::table! {
    use diesel::sql_types::*;
    use crate::models::settings::ReadModeMapping;

    settings (user_id) {
        user_id -> Integer,
        page_size -> Integer,
        read_mode -> ReadModeMapping,
        expire_read_after_days -> Nullable<Integer>,
        expire_unread_after_days -> Nullable<Integer>,
        read_delay_secs -> Integer,
    }
}

diesel::table! {
    shortcut_overrides (user_id, shortcut_action) {
        user_id -> Integer,
        shortcut_action -> Text,
        key -> Text,
    }
}

diesel::table! {
    use diesel::sql_types::*;
    use crate::models::webhook::WebhookKindMapping;

    webhooks (id) {
        id -> Integer,
        name -> Text,
        url -> Text,
        kind -> WebhookKindMapping,
        payload_template -> Nullable<Text>,
        created_at -> TimestamptzSqlite,
        user_id -> Integer,
    }
}

diesel::joinable!(expired_posts -> feeds (feed_id));
diesel::joinable!(feed_icons -> feeds (feed_id));
diesel::joinable!(feed_webhooks -> feeds (feed_id));
diesel::joinable!(feed_webhooks -> webhooks (webhook_id));
diesel::joinable!(feeds -> folders (folder_id));
diesel::joinable!(feeds -> local_users (user_id));
diesel::joinable!(folders -> local_users (user_id));
diesel::joinable!(host_credentials -> local_users (user_id));
diesel::joinable!(post_archive -> local_users (user_id));
diesel::joinable!(posts -> feeds (feed_id));
diesel::joinable!(sessions -> local_users (user_id));
diesel::joinable!(settings -> local_users (user_id));
diesel::joinable!(shortcut_overrides -> local_users (user_id));
diesel::joinable!(webhooks -> local_users (user_id));

diesel::allow_tables_to_appear_in_same_query!(
    expired_posts,
    feed_icons,
    feed_webhooks,
    feeds,
    folders,
    host_credentials,
    local_instance,
    local_users,
    post_archive,
    posts,
    sessions,
    settings,
    shortcut_overrides,
    webhooks,
);
