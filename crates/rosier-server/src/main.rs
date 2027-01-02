//! Local administration and startup. There is no implicit desktop database.
mod auth;
mod files;
mod gateway;
mod library;
mod local;
mod owner;
mod remote;
mod workers;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, Subcommand};
use library::Library;
use local::Config;
use rosier_core::SourceId;
use tokio::net::TcpListener;
use tracing_subscriber::{Layer as _, filter::Targets, layer::SubscriberExt as _, util::SubscriberInitExt as _};
use workers::{Control, Mode, Status};

#[derive(Parser)]
#[command(version, about = "Manage and serve one local Rosier library")]
struct Cli {
    /// Existing or new local Rosier database.
    #[arg(long, global = true, env = "ROSIER_SERVER_DATABASE")]
    database: Option<PathBuf>,
    /// JSON settings file. Required for service and source commands.
    #[arg(long, global = true, env = "ROSIER_SERVER_CONFIG")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Initialize missing files, keep existing settings and library.
    Init { file: Option<PathBuf> },
    /// Inspect the database without upgrading it.
    Info { file: Option<PathBuf> },
    /// Open the database for writing, applying any upgrades.
    Migrate { file: Option<PathBuf> },
    /// Check credentials, library access and shared roots.
    CheckConfig,
    /// Show local worker diagnostics as JSON.
    Status,
    /// Administer the remote owner locally.
    #[command(subcommand)]
    Owner(owner::Command),
    /// Serve health probes and the authenticated API.
    Serve {
        /// Override the configured loopback address. Port 0 selects a free port.
        #[arg(long)]
        bind: Option<SocketAddr>,
    },
    /// Manage shared sources locally.
    #[command(subcommand)]
    Source(SourceCommand),
}

#[derive(Subcommand)]
enum SourceCommand {
    /// Show public source IDs, paths and sharing state locally.
    List,
    /// Share an exact source root, registering it if new.
    Share { folder: PathBuf },
    /// Stop sharing without deleting the source or its index.
    Unshare { id: SourceId },
    /// Request one source or all shared sources. Run locally when stopped.
    Rescan { id: Option<SourceId> },
}

fn main() -> Result<()> {
    if std::env::args_os().len() == 1 {
        println!("rosier-server {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let cli = Cli::parse();
    let targets = Targets::new().with_target("rosier_server", tracing::Level::INFO);
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().json().with_writer(std::io::stderr).with_filter(targets))
        .init();
    if let Err(error) = execute(cli) {
        if let Some(error) = error.downcast_ref::<rosier_store::Unsupported>() {
            bail!("{error}, upgrade rosier-server to match the library");
        }
        if rosier_store::busy(&error) {
            bail!("library writer is busy, retry when the other writer finishes");
        }
        return Err(error);
    }
    Ok(())
}

fn execute(cli: Cli) -> Result<()> {
    let positional = match &cli.command {
        Command::Init { file } | Command::Info { file } | Command::Migrate { file } => file.as_ref(),
        _ => None,
    };
    let database = positional.or(cli.database.as_ref()).context("specify --database or ROSIER_SERVER_DATABASE")?;
    local::check_database_location(database)?;
    match cli.command {
        Command::Info { .. } => return library::info(&rosier_store::open_read_only(database)?),
        Command::Migrate { .. } => return library::info(&rosier_store::open(database)?),
        Command::Init { .. } => {
            let db = library::initialize(database)?;
            if let Some(path) = cli.config {
                Config::init(&path)?;
            }
            return library::info(&db);
        }
        _ => {}
    }
    let path = cli.config.context("specify --config or ROSIER_SERVER_CONFIG")?;
    let mut config = Config::read(&path)?;
    let library = Library::open(database, &path)?;
    let mode = match cli.command {
        Command::Owner(command) => return owner::run(&library, command),
        Command::Status => return Status::show(&library),
        Command::Source(command) => match command {
            SourceCommand::List => return library.list(),
            SourceCommand::Share { folder } => {
                println!("shared={}", library.share(&folder)?);
                return Ok(());
            }
            SourceCommand::Unshare { id } => return library.unshare(id),
            SourceCommand::Rescan { id } => {
                library.request(id)?;
                Mode::Once(id)
            }
        },
        Command::Serve { bind } => {
            if let Some(bind) = bind {
                ensure!(bind.ip().is_loopback(), "bind to a loopback address");
                config.bind = bind;
            }
            Mode::Service
        }
        Command::CheckConfig => {
            gateway::Gateway::configured(&config)?;
            auth::check(&library, config.proxy.is_some())?;
            library.check()?;
            println!("ok");
            return Ok(());
        }
        _ => unreachable!("file commands returned above"),
    };

    let Some(_lock) = Status::claim(&library.path, &mode)? else {
        println!("queued");
        return Ok(());
    };
    let status = Status::start(&library, config.workers)?;
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(run(library, config, mode, status))
}

async fn run(library: Library, config: Config, mode: Mode, mut status: Status) -> Result<()> {
    let library = Arc::new(library);
    let control = Arc::new(Control::default());
    let listener = if matches!(mode, Mode::Service) {
        let gateway = gateway::Gateway::configured(&config)?;
        library.check()?;
        let auth = Arc::new(auth::Auth::start(library.clone(), config.proxy.is_some())?);
        let listener = TcpListener::bind(config.bind).await.with_context(|| {
            format!("cannot bind {}, check for an occupied port or choose another with --bind", config.bind)
        })?;
        status.listening(&library, listener.local_addr()?)?;
        Some((listener, auth, gateway))
    } else {
        None
    };
    control.ready.store(true, Ordering::Relaxed);
    let worker_control = control.clone();
    let mut workers = tokio::task::spawn_blocking(move || workers::run(library, config, status, &worker_control, mode));
    let serve = async {
        let Some((listener, auth, gateway)) = listener else { return std::future::pending().await };
        let state = control.clone();
        let app = rosier_server_handlers::router(move || state.ready.load(Ordering::Relaxed), auth);
        tracing::info!(listen = %listener.local_addr()?, "listening");
        gateway::serve(listener, app, gateway).await
    };
    let result = tokio::select! {
        result = &mut workers => return result?,
        result = serve => result,
        result = shutdown() => result,
    };
    // Dropping serve closes the listener. Runtime teardown cancels idle client
    // reads. Hold the service lock until all admitted writes have returned.
    control.stop();
    workers.await??;
    tracing::info!("stopped");
    Ok(result?)
}

async fn shutdown() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            _ = terminate.recv() => Ok(()),
            result = tokio::signal::ctrl_c() => result,
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}
