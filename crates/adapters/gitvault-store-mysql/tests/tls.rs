//! `MysqlConnection` against a real MySQL 8 with TLS.
//!
//! Ignored by default. Run with `GITVAULT_TEST_MYSQL_URL` and
//! `GITVAULT_TEST_MYSQL_CA_FILE` (the server's CA, `ca.pem` in its data
//! directory) set:
//! `cargo test -p gitvault-store-mysql --test tls -- --ignored`.

use std::path::PathBuf;

use gitvault_store_mysql::MysqlConnection;
use sqlx::Row;

mod common;

fn ca_file() -> PathBuf {
    PathBuf::from(std::env::var("GITVAULT_TEST_MYSQL_CA_FILE").expect("GITVAULT_TEST_MYSQL_CA_FILE must be set"))
}

#[tokio::test]
#[ignore = "needs MySQL 8 with TLS: set GITVAULT_TEST_MYSQL_URL and GITVAULT_TEST_MYSQL_CA_FILE"]
async fn a_ca_file_requires_tls_and_verifies_the_server() {
    let ca = ca_file();
    let pool = MysqlConnection::new(&common::url(), Some(&ca)).unwrap().pool(1).await.expect("verified TLS connection");
    let row = sqlx::query("SHOW SESSION STATUS LIKE 'Ssl_cipher'").fetch_one(&pool).await.unwrap();
    let cipher: String = row.try_get(1).unwrap();
    assert!(!cipher.is_empty(), "the session is encrypted");

    // A certificate that is not the server's CA fails verification.
    let wrong = ca.with_file_name("client-cert.pem");
    let err = MysqlConnection::new(&common::url(), Some(&wrong)).unwrap().pool(1).await.unwrap_err();
    // rustls reports it through the stream (`Io`, `InvalidCertificate`).
    assert!(format!("{err:?}").contains("InvalidCertificate"), "{err:?}");
}

#[tokio::test]
#[ignore = "needs MySQL 8 with TLS: set GITVAULT_TEST_MYSQL_URL and GITVAULT_TEST_MYSQL_CA_FILE"]
async fn without_a_ca_file_the_url_settings_apply() {
    let pool = MysqlConnection::new(&common::url(), None).unwrap().pool(1).await.expect("connects");
    let one: i64 = sqlx::query_scalar("SELECT 1").fetch_one(&pool).await.unwrap();
    assert_eq!(one, 1);
}
