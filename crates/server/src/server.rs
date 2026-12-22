use actix_web::{App, HttpServer, dev::Server, web};
use api_utils::context::WyrmContext;
use database::models::instance::LocalInstance;
use std::sync::{Arc, RwLock};
use tracing::{info, warn};
use wyrm_auth::Auth;
use wyrm_rss::{
    scheduled_tasks,
    worker::{FeedWorker, WorkerCommand},
};
use wyrm_utils::{
    config::WyrmStartupConfig,
    error::{DatabaseError, ServerError},
    result::WyrmResult,
};

pub async fn start_server() -> WyrmResult<()> {
    info!("Loading startup config");
    let startup_conf = WyrmStartupConfig::load()?;

    let mut auth = Auth::new(&startup_conf)?;

    info!("Establishing database connection for migrations");
    let mut db_sync_conn = database::establish_sync_connection(&startup_conf)?;

    info!("Running database migrations");
    database::run_server_migrations(&mut db_sync_conn).map_err(DatabaseError::MigrationError)?;

    info!("Creating database pool");
    let db_pool = database::create_pool(&startup_conf).await?;

    let instance = LocalInstance::get(&db_pool).await?;

    // Instance not yet set up. Generate token and log it.
    if !instance.is_setup {
        auth = auth.with_setup_token();
    }

    if let Some(token) = auth.setup_token() {
        warn!("No owner account yet. Open Wyrm and enter this setup token: {token}");
    }

    let auth = web::Data::new(auth);

    let local_instance = LocalInstance::get(&db_pool).await?;
    let local_instance = Arc::new(RwLock::new(local_instance));

    let (tx, rx) = tokio::sync::mpsc::channel::<WorkerCommand>(1);

    let ctx = web::Data::new(WyrmContext {
        db_pool: db_pool.clone(),
        local_instance: local_instance.clone(),
        worker_tx: tx,
        run_as_demo: startup_conf.run_as_demo,
    });

    scheduled_tasks::spawn(db_pool.clone());

    tokio::spawn(async move {
        let mut rss_worker = FeedWorker::new(db_pool, local_instance);
        let _ = rss_worker.run(rx).await;
    });

    info!("Starting up HTTP server");
    let server = spin_up_http_server(startup_conf, ctx, auth)?;

    // actix stops gracefully on SIGTERM, SIGINT or SIGQUIT (Ctrl-C on Windows).
    server.await.map_err(ServerError::Run)?;

    Ok(())
}

fn spin_up_http_server(
    startup_conf: WyrmStartupConfig,
    ctx: web::Data<WyrmContext>,
    auth: web::Data<Auth>,
) -> WyrmResult<Server> {
    let bind = startup_conf.bind;
    let port = startup_conf.port;
    let server = HttpServer::new(move || {
        App::new()
            .app_data(ctx.clone())
            .app_data(auth.clone())
            .configure(api_routes::config)
    })
    .bind((bind, port))
    .map_err(ServerError::Bind)?
    .run();

    Ok(server)
}
