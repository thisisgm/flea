mod args;
mod config;
mod json;
mod radio;
mod receive;
mod transfer;

use std::fmt::Display;
use std::io;
use std::process::ExitCode;
use std::sync::OnceLock;

use serde_json::json;
use tokio::signal::unix::{signal, SignalKind};

use self::json::emit;
use args::Command;
use config::Config;

pub struct Failure {
    exit: u8,
    code: &'static str,
    reason: String,
}

impl Failure {
    pub fn new(exit: u8, code: &'static str, reason: impl Display) -> Self {
        Self {
            exit,
            code,
            reason: reason.to_string(),
        }
    }

    pub fn radio(reason: impl Display) -> Self {
        Self::new(3, "no_radio", reason)
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        let code = match error.kind() {
            io::ErrorKind::TimedOut => "timeout",
            _ => "failed",
        };
        Self::new(1, code, error)
    }
}

static STOP: OnceLock<tokio::sync::watch::Receiver<bool>> = OnceLock::new();

pub async fn run() -> ExitCode {
    let command = match args::parse(std::env::args_os().skip(1)) {
        Ok(parsed) => parsed,
        Err(error) => {
            eprintln!("{error}\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    if let Err(error) = install_signals() {
        eprintln!("flea-airdrop: {error}");
        return ExitCode::FAILURE;
    }
    let to = match &command {
        Command::Send(to, _) => Some(to.clone()),
        _ => None,
    };
    match dispatch(command).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("flea-airdrop: {}", error.reason);
            let mut report = json!({"event":"failed","code":error.code,"reason":error.reason});
            if let Some(to) = to {
                report["to"] = json!(to);
            }
            let _ = emit(report);
            ExitCode::from(error.exit)
        }
    }
}

async fn dispatch(command: Command) -> Result<(), Failure> {
    match command {
        Command::Help => println!("{}", args::USAGE),
        Command::Doctor => emit(radio::doctor().await)?,
        Command::Status => emit(radio::status(Config::load()?).await)?,
        Command::Configure(changes) => emit(radio::status(Config::set(changes)?).await)?,
        Command::Up(seconds, retry_busy) => radio::up(seconds, retry_busy).await?,
        Command::Down => radio::down().await?,
        Command::ReceiveStatus => emit(receive::status())?,
        Command::StopReceive => receive::stop().await?,
        Command::Browse(seconds) => transfer::browse(seconds, Config::load()?).await?,
        Command::Send(to, paths) => transfer::send(to, paths, Config::load()?).await?,
        Command::Receive(changes, auto_accept) => {
            let mut config = Config::load()?;
            config.apply(changes)?;
            receive::run(config, auto_accept).await?;
        }
    }
    Ok(())
}

fn install_signals() -> io::Result<()> {
    let mut term = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let (send, receive) = tokio::sync::watch::channel(false);
    if STOP.set(receive).is_ok() {
        tokio::spawn(async move {
            tokio::select! {
                _ = term.recv() => {},
                _ = interrupt.recv() => {},
            }
            let _ = send.send(true);
        });
    }
    Ok(())
}

async fn stopped() {
    let Some(mut receiver) = STOP.get().cloned() else {
        return std::future::pending().await;
    };
    let _ = receiver.wait_for(|stop| *stop).await;
}
