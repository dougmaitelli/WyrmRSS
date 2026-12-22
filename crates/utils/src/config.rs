use crate::{
    error::{ServerError, WyrmError},
    result::WyrmResult,
};
use config::{Config, Environment, File};
use serde::Deserialize;
use smart_default::SmartDefault;
use std::net::{IpAddr, Ipv4Addr};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatabaseKind {
    Sqlite,
    Postgres,
}

#[derive(Debug, Clone, Deserialize, SmartDefault)]
#[serde(default)]
/// Built from wyrm.toml or env vars
pub struct WyrmStartupConfig {
    /// SQLite file path, PostgreSQL URL or PostgreSQL keyword=value connection string.
    #[default("data/wyrm.db")]
    pub database_connection: String,
    /// Max number of active database connections
    #[default(30)]
    pub database_pool_size: usize,
    /// Bind to IP addr
    #[default(IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0)))]
    pub bind: IpAddr,
    /// Port to listen on
    #[default(3001)]
    pub port: u16,
    /// Externally reachable URL of this instance, e.g. `https://rss.example.com`.
    pub public_url: String,
    /// OIDC provider's issuer URL, e.g. `https://sso.example.com/realms/wyrm`.
    pub oidc_issuer_url: Option<String>,
    /// Client ID registered for Wyrm at the OIDC provider.
    pub oidc_client_id: Option<String>,
    /// Client secret, for confidential clients. Omit for public clients.
    pub oidc_client_secret: Option<String>,
    /// Comma-separated subject allowlist. Omit to allow any user
    /// authenticated by the configured OIDC provider.
    pub oidc_allowed_subjects: Option<String>,
    /// Whether or not this server is running in demo mode.
    /// Demo mode means certain APIs are restricted.
    /// Used for https://demo.wyrmrss.com
    pub run_as_demo: bool,
}

impl WyrmStartupConfig {
    pub fn load() -> WyrmResult<Self> {
        let config: Self = Config::builder()
            .add_source(File::with_name("config/wyrm.toml").required(false))
            .add_source(Environment::with_prefix("WYRM"))
            .build()?
            .try_deserialize()?;
        // Fail fast on a missing or malformed public_url.
        config.public_url()?;
        Ok(config)
    }

    /// Select a backend without interpreting credentials or validating PostgreSQL options.
    pub fn database_kind(&self) -> WyrmResult<DatabaseKind> {
        let connection = self.database_connection.as_str();
        // A keyword/value DSN can start with any option, with whitespace around `=`.
        // An explicit path like `./name=value.db` is still a filename.
        if connection.starts_with("postgres://")
            || connection.starts_with("postgresql://")
            || connection
                .split_once('=')
                .is_some_and(|(key, _)| !key.contains(['/', '\\', ':', '?']))
        {
            return Ok(DatabaseKind::Postgres);
        }

        // Exempt Windows extended paths and drive letters from the URI checks.
        let path = connection.strip_prefix(r"\\?\").unwrap_or(connection);
        let path = match path.as_bytes() {
            [drive, b':', b'/' | b'\\', ..] if drive.is_ascii_alphabetic() => &path[2..],
            _ => path.strip_prefix("//").unwrap_or(path),
        };
        // SQLite opens a temporary database for an empty path. Reject URI syntax too,
        // including `file:` memory databases and malformed or unsupported server URLs.
        if path.trim().is_empty() || path.contains([':', '?', '\0']) || path.contains("//") {
            return Err(ServerError::Config(
                "database_connection must be a persistent SQLite file path or a PostgreSQL \
                 connection string"
                    .into(),
            )
            .into());
        }

        Ok(DatabaseKind::Sqlite)
    }

    /// `public_url` parsed and validated: an http(s) origin with nothing after host and port.
    pub fn public_url(&self) -> WyrmResult<Url> {
        if self.public_url.trim().is_empty() {
            return Err(ServerError::Config("public_url is required".into()).into());
        }

        let invalid =
            |reason: &str| WyrmError::from(ServerError::Config(format!("public_url {reason}")));

        let url = Url::parse(self.public_url.trim()).map_err(|_| invalid("is not a valid URL"))?;

        if !matches!(url.scheme(), "http" | "https") {
            return Err(invalid("must use http or https"));
        }
        if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
            return Err(invalid("must not have a path, query or fragment"));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(invalid("must not contain credentials"));
        }
        Ok(url)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database_kind(connection: &str) -> WyrmResult<DatabaseKind> {
        WyrmStartupConfig {
            database_connection: connection.into(),
            ..Default::default()
        }
        .database_kind()
    }

    #[test]
    fn omitted_connection_defaults_to_a_local_file() {
        let config: WyrmStartupConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(config.database_connection, "data/wyrm.db");
        assert_eq!(config.database_kind().unwrap(), DatabaseKind::Sqlite);
        assert!(config.public_url().is_err());
    }

    #[test]
    fn sqlite_accepts_platform_file_paths() {
        for path in [
            "wyrm.db",
            "./name=value.db",
            "/var/lib/Wyrm RSS/feeds.db",
            r"C:\Users\Alice Smith\wyrm.db",
            "D:/data/wyrm.db",
            r"\\?\C:\data\wyrm.db",
            r"\\server\share\wyrm.db",
            "//server/share/wyrm.db",
        ] {
            assert_eq!(database_kind(path).unwrap(), DatabaseKind::Sqlite);
        }
    }

    #[test]
    fn postgres_accepts_urls_and_keyword_value_connections() {
        for connection in [
            "postgres://user:pass@localhost/wyrm",
            "postgresql:///wyrm?host=/var/run/postgresql",
            "host=localhost dbname=wyrm",
            "  application_name = 'Wyrm RSS' host = /var/run/postgresql",
            "password='a b=c://d' user=wyrm",
        ] {
            assert_eq!(database_kind(connection).unwrap(), DatabaseKind::Postgres);
        }
    }

    #[test]
    fn nonpersistent_databases_and_unsupported_urls_are_not_files() {
        for connection in [
            "",
            "   ",
            ":memory:",
            "file::memory:?cache=shared",
            "file:wyrm?mode=memory",
            "sqlite://data/wyrm.db",
            "x://unsupported/wyrm",
            "postgres:/user:secret@localhost/wyrm",
            "postgresql//localhost/wyrm",
            "mysql://user:secret@localhost/wyrm?ssl=true",
        ] {
            let error = database_kind(connection).unwrap_err();
            assert!(!error.to_string().contains("secret"));
        }
    }
}
