use std::process::ExitCode;
use std::time::Duration;

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("flea-airdrop: {error}");
            return ExitCode::FAILURE;
        }
    };
    let exit = runtime.block_on(flea_airdrop::cli::run());
    runtime.shutdown_timeout(Duration::from_millis(500));
    exit
}
