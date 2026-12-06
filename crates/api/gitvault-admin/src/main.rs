//! `gitvault-admin` binary: parses argv and the environment, then runs one
//! command against MySQL (when a URL is configured) or in-memory stores.

use std::process::ExitCode;

use gitvault_admin::config::Config;
use gitvault_admin::{execute_mysql, parse_args, MemoryBackend, USAGE};

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), None | Some("-h" | "--help" | "help")) {
        eprintln!("{USAGE}");
        return if args.is_empty() { ExitCode::from(2) } else { ExitCode::SUCCESS };
    }
    let cmd = match parse_args(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("gitvault-admin: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let cfg = match Config::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("gitvault-admin: configuration error: {e}");
            return ExitCode::from(2);
        }
    };
    let mut out = std::io::stdout();
    let result = match &cfg.mysql_url {
        Some(url) => execute_mysql(&cmd, &cfg, url.expose(), &mut out).await,
        None => {
            eprintln!("gitvault-admin: no GITVAULT_MYSQL_URL; using in-memory stores, nothing will persist");
            MemoryBackend::default().execute(&cmd, &cfg, &mut out).await
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gitvault-admin: {e}");
            ExitCode::FAILURE
        }
    }
}
