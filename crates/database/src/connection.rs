use crate::{
    models::{
        feed::{DisplayMode, DisplayModeMapping},
        host_credential::{HostCredentialKind, HostCredentialKindMapping},
        instance::{RegistrationMode, RegistrationModeMapping},
        session::{AuthMethod, AuthMethodMapping},
        settings::{ReadMode, ReadModeMapping},
        webhook::{WebhookKind, WebhookKindMapping},
    },
    newtypes::{Filters, FiltersSql},
};
use chrono::{DateTime, Utc};
use diesel::{
    backend::Backend,
    deserialize::{self, FromSql},
    serialize::{self, Output, ToSql},
    sql_types::{HasSqlType, TimestamptzSqlite},
    sqlite::Sqlite,
};
use diesel_async::sync_connection_wrapper::SyncConnectionWrapper;

pub type AsyncSqlite = SyncConnectionWrapper<diesel::SqliteConnection>;

#[derive(diesel::MultiConnection)]
#[diesel_async]
#[cfg_attr(
    feature = "postgres",
    expect(
        clippy::large_enum_variant,
        reason = "Diesel needs concrete drivers, and the pool allocates this once per connection"
    )
)]
pub enum DatabaseConn {
    #[cfg(feature = "postgres")]
    Postgres(diesel_async::AsyncPgConnection),
    Sqlite(AsyncSqlite),
}

// Diesel's combined backend needs explicit mappings for non-primitive types.
// Delegate to each driver's existing serializers, including native PostgreSQL enums.
macro_rules! mapping {
    ($rust:ty, $sql:ty, $wire:ident) => {
        impl HasSqlType<$sql> for MultiBackend {
            fn metadata(lookup: &mut Self::MetadataLookup) -> Self::TypeMetadata {
                Self::lookup_sql_type::<$wire>(lookup)
            }
        }

        impl FromSql<$sql, MultiBackend> for $rust {
            fn from_sql(value: MultiRawValue<'_>) -> deserialize::Result<Self> {
                value.from_sql::<Self, $wire>()
            }
        }

        impl ToSql<$sql, MultiBackend> for $rust {
            fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, MultiBackend>) -> serialize::Result {
                out.set_value(($wire, self));
                Ok(serialize::IsNull::No)
            }
        }
    };
}

// DbEnum implements Queryable for each native driver, not the combined one.
macro_rules! enum_mapping {
    ($rust:ty, $sql:ident) => {
        mapping!($rust, $sql, $sql);

        impl diesel::Queryable<$sql, MultiBackend> for $rust {
            type Row = Self;

            fn build(value: Self) -> deserialize::Result<Self> {
                Ok(value)
            }
        }
    };
}

enum_mapping!(AuthMethod, AuthMethodMapping);
enum_mapping!(DisplayMode, DisplayModeMapping);
enum_mapping!(HostCredentialKind, HostCredentialKindMapping);
enum_mapping!(ReadMode, ReadModeMapping);
enum_mapping!(RegistrationMode, RegistrationModeMapping);
enum_mapping!(WebhookKind, WebhookKindMapping);
mapping!(Filters, FiltersSql, FiltersSql);

// The same UTC instant is stored as text on SQLite and binary timestamptz on PostgreSQL.
#[derive(diesel::sql_types::SqlType)]
#[diesel(sqlite_type(name = "Text"))]
#[cfg_attr(feature = "postgres", diesel(postgres_type(name = "timestamptz")))]
struct UtcTimestamp;

macro_rules! timestamp_codec {
    ($db:ty, $sql:ty) => {
        impl FromSql<UtcTimestamp, $db> for DateTime<Utc> {
            fn from_sql(value: <$db as Backend>::RawValue<'_>) -> deserialize::Result<Self> {
                <Self as FromSql<$sql, $db>>::from_sql(value)
            }
        }

        impl ToSql<UtcTimestamp, $db> for DateTime<Utc> {
            fn to_sql<'b>(&'b self, out: &mut Output<'b, '_, $db>) -> serialize::Result {
                <Self as ToSql<$sql, $db>>::to_sql(self, out)
            }
        }
    };
}

#[cfg(feature = "postgres")]
timestamp_codec!(diesel::pg::Pg, diesel::sql_types::Timestamptz);
timestamp_codec!(Sqlite, TimestamptzSqlite);
mapping!(DateTime<Utc>, TimestamptzSqlite, UtcTimestamp);

// ON CONFLICT is supported by both drivers, but not by Diesel's combined SQL dialect.
macro_rules! execute_upsert {
    ($conn:expr, $query:expr) => {
        match &mut *$conn {
            #[cfg(feature = "postgres")]
            crate::DatabaseConn::Postgres(pg) => $query.execute(pg).await,
            crate::DatabaseConn::Sqlite(sqlite) => $query.execute(sqlite).await,
        }
    };
}

// ReturningClause is emitted separately for each driver. Pass the columns themselves,
// not a SelectBy expression tied to the outer MultiBackend.
pub(crate) fn returning<T: diesel::Selectable<MultiBackend>>() -> T::SelectExpression {
    T::construct_selection()
}

#[cfg(feature = "postgres")]
diesel::infix_operator!(ILike, " ILIKE ");

macro_rules! filter_search {
    ($conn:expr, $query:expr, $title:expr, $description:expr, $search:expr) => {{
        let pattern = format!("%{}%", $search);
        match &*$conn {
            #[cfg(feature = "postgres")]
            crate::DatabaseConn::Postgres(_) => {
                use diesel::{expression::AsExpression, sql_types::Text};
                let bind = <String as AsExpression<Text>>::as_expression;
                $query.filter(
                    crate::connection::ILike::new($title, bind(pattern.clone()))
                        .or(crate::connection::ILike::new($description, bind(pattern))),
                )
            }
            crate::DatabaseConn::Sqlite(_) => {
                $query.filter($title.like(pattern.clone()).or($description.like(pattern)))
            }
        }
    }};
}
