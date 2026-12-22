//! Exercise the same Cargo-built server through its public setup and sign-in routes.
use reqwest::{Client, StatusCode, header::SET_COOKIE};
use serde_json::{Value, json};
use std::{env, fs, net::TcpListener, path::PathBuf, process, time::Duration};
use tokio::{
    net::TcpSocket,
    process::{Child, Command},
    time::{sleep, timeout},
};

const TIMEOUT: Duration = Duration::from_secs(15);

struct Deployment {
    dir: PathBuf,
    client: Client,
}

impl Deployment {
    fn new(label: &str) -> Self {
        let dir = env::temp_dir().join(format!("wyrm-{label}-{}", process::id()));
        fs::create_dir(&dir).unwrap();
        Self {
            dir,
            client: Client::builder()
                .no_proxy()
                .timeout(TIMEOUT)
                .build()
                .unwrap(),
        }
    }

    fn spawn(&self, database: Option<&str>) -> (Child, String) {
        let addr = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap();
        let origin = format!("http://{addr}");
        // Neither a developer's config/wyrm.toml nor the workspace tests' PostgreSQL URL
        // should be visible to a child, especially when testing the default.
        let log = fs::File::create(self.dir.join("server.log")).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_wyrm-server"));
        for (key, _) in env::vars_os() {
            if key.as_encoded_bytes().starts_with(b"WYRM_") {
                command.env_remove(key);
            }
        }
        command
            .current_dir(&self.dir)
            .env("WYRM_BIND", "127.0.0.1")
            .env("WYRM_PORT", addr.port().to_string())
            .env("WYRM_PUBLIC_URL", &origin)
            .env("NO_COLOR", "1")
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .kill_on_drop(true);
        if let Some(database) = database {
            command.env("WYRM_DATABASE_CONNECTION", database);
        }
        (command.spawn().unwrap(), origin)
    }

    fn log(&self) -> String {
        fs::read_to_string(self.dir.join("server.log")).unwrap()
    }

    async fn start(&self, database: Option<&str>, is_setup: bool) -> (Child, String) {
        let (mut child, origin) = self.spawn(database);
        let url = format!("{origin}/api/v1/instance");
        let instance: Value = timeout(TIMEOUT, async {
            loop {
                if let Some(status) = child.try_wait().unwrap() {
                    panic!("server exited during startup: {status}\n{}", self.log());
                }
                match self.client.get(&url).send().await {
                    Err(e) if e.is_connect() => sleep(Duration::from_millis(25)).await,
                    reply => {
                        let response = reply.unwrap().error_for_status().unwrap();
                        break response.json().await.unwrap();
                    }
                }
            }
        })
        .await
        .expect("server did not become ready");
        assert_eq!(instance["is_setup"], is_setup);
        (child, origin)
    }

    async fn setup_and_restart(&self, initial: Option<&str>, restart: Option<&str>) {
        let (mut first, origin) = self.start(initial, false).await;
        let log = self.log();
        let (_, token) = log
            .split_once("setup token: ")
            .expect("missing setup token");
        let mut credentials = json!({
            "token": token.lines().next().unwrap().trim(),
            "username": "owner",
            "password": "test-password",
        });
        self.authenticate(&origin, "instance/setup", &credentials)
            .await;
        first.kill().await.unwrap();

        let (mut second, origin) = self.start(restart, true).await;
        credentials.as_object_mut().unwrap().remove("token");
        self.authenticate(&origin, "auth/login", &credentials).await;
        second.kill().await.unwrap();
    }

    async fn authenticate(&self, origin: &str, route: &str, body: &Value) {
        let response = self
            .client
            .post(format!("{origin}/api/v1/{route}"))
            .header("Origin", origin)
            .header("X-Wyrm-CSRF", "1")
            .json(body)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NO_CONTENT, "{route}");
        assert!(response.headers().contains_key(SET_COOKIE));
    }
}

impl Drop for Deployment {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[tokio::test]
async fn default_sqlite_preserves_the_owner_across_restarts() {
    let deployment = Deployment::new("sqlite");
    deployment.setup_and_restart(None, None).await;
    assert!(deployment.dir.join("data/wyrm.db").is_file());
}

#[tokio::test]
#[ignore = "requires a fresh wyrm_runtime_test database on WYRM_TEST_POSTGRES_PORT"]
async fn postgres_url_opens_an_existing_deployment() {
    // Only target the disposable CI database, never the configured application database.
    let port: u16 = env::var("WYRM_TEST_POSTGRES_PORT")
        .unwrap()
        .parse()
        .unwrap();
    let conninfo =
        format!("host=127.0.0.1 port={port} user=wyrm password=wyrm dbname=wyrm_runtime_test");
    let url = format!("postgres://wyrm:wyrm@127.0.0.1:{port}/wyrm_runtime_test");
    let deployment = Deployment::new("postgres");
    deployment
        .setup_and_restart(Some(&conninfo), Some(&url))
        .await;
    assert!(!deployment.dir.join("data/wyrm.db").exists());
}

#[tokio::test]
async fn unreachable_postgres_fails_instead_of_creating_sqlite() {
    // Reserve a local port without listening, so connecting is guaranteed to fail.
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = socket.local_addr().unwrap();
    let url = format!("postgresql://wyrm@{addr}/wyrm");
    let deployment = Deployment::new("unreachable");
    let (mut child, _) = deployment.spawn(Some(&url));
    let status = timeout(TIMEOUT, child.wait())
        .await
        .expect("server kept running despite PostgreSQL being unreachable")
        .unwrap();
    assert!(!status.success());
    let log = deployment.log();
    assert!(log.contains(&addr.port().to_string()), "{log}");
    assert!(!deployment.dir.join("data/wyrm.db").exists());
}
