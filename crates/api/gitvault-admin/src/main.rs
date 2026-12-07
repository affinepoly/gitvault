//! `gitvault-admin` binary: parses argv and the environment, then runs one
//! command against MySQL (when a URL is configured) or in-memory stores.

use std::process::ExitCode;

use gitvault_admin::config::Config;
use gitvault_admin::secrets::{MysqlSecretRows, SecretsCommand};
use gitvault_admin::{execute_mysql, parse_args, MemoryBackend, USAGE};

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(String::as_str), None | Some("-h" | "--help" | "help")) {
        eprintln!("{USAGE}");
        return if args.is_empty() { ExitCode::from(2) } else { ExitCode::SUCCESS };
    }
    if args.first().map(String::as_str) == Some("secrets") {
        return secrets(&args[1..]).await;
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

/// `secrets keygen` needs no other settings; `secrets reencrypt` needs the
/// key ring and the MySQL URL.
async fn secrets(rest: &[String]) -> ExitCode {
    let cmd = match SecretsCommand::parse(rest) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("gitvault-admin: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let mut out = std::io::stdout();
    let result = match cmd {
        SecretsCommand::Keygen { dir } => SecretsCommand::keygen(&dir, &mut out),
        SecretsCommand::Reencrypt { dry_run } => {
            let keyring = match std::env::var_os("GITVAULT_SECRETS_KEYRING").filter(|v| !v.is_empty()) {
                Some(p) => gitvault_secrets::Keyring::load(std::path::Path::new(&p)).map_err(|e| format!("GITVAULT_SECRETS_KEYRING: {e}")),
                None => Err("GITVAULT_SECRETS_KEYRING is required".into()),
            };
            let cfg = Config::from_env().map_err(|e| format!("configuration error: {e}"));
            match (keyring, cfg) {
                (Ok(ring), Ok(cfg)) => match &cfg.mysql_url {
                    None => Err("secrets reencrypt needs a MySQL URL".into()),
                    Some(url) => match async { gitvault_store_mysql::MysqlConnection::from_env(url.expose())?.pool(2).await }.await {
                        // The URL holds a password: never echo it or the driver's message.
                        Err(_) => Err("cannot connect to MySQL".into()),
                        Ok(pool) => SecretsCommand::reencrypt(ring, &MysqlSecretRows::new(pool), dry_run, &mut out).await,
                    },
                },
                (Err(e), _) | (_, Err(e)) => Err(e),
            }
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
