use std::process::ExitCode;

use flea_airdrop::daemon::service::{serve, Options};
use flea_airdrop::radio::native_brcm::{capabilities, Unified};
use flea_airdrop::radio::rundir::{RunDir, RUN_DIR};
use tokio::signal::unix::{signal, SignalKind};

#[path = "flea_airdropd/log.rs"]
mod log;

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() -> ExitCode {
    tracing::subscriber::set_global_default(log::Stderr::default())
        .expect("the daemon installs one tracing subscriber");
    if std::env::args_os().len() != 1 {
        eprintln!("Usage: flea-airdropd");
        return ExitCode::from(2);
    }
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("flea-airdropd: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), String> {
    let mut term = signal(SignalKind::terminate()).map_err(|error| error.to_string())?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|error| error.to_string())?;
    let dir = RunDir::new(RUN_DIR);
    serve(
        Unified::new(dir.clone())?,
        move || capabilities(dir.clone()),
        Options {
            bus: None,
            polkit: true,
        },
        async move {
            tokio::select! {
                _ = term.recv() => {},
                _ = interrupt.recv() => {},
            }
        },
    )
    .await
}
