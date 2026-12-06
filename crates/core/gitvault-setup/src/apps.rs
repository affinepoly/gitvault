//! Built-in OAuth applications (db/seeds.rb:159-182).
//!
//! - GitVault CLI: always, keyed by `GITVAULT_CLI_CLIENT_ID`
//!   (lib/apps/privileged/github_cli.rb:8), device flow enabled.
//! - Gist: only when a Gist client id and secret are configured
//!   (`GitVault.gist_oauth_client_id && GitVault.gist_oauth_secret_key`,
//!   db/seeds.rb:159-171). The secret is stored as
//!   `OauthApplicationClientSecret.hash_for` = base64 SHA-256
//!   (packages/app_security/app/models/oauth_application_client_secret.rb:28-30)
//!   plus its last eight characters; the raw secret is never stored or shown.
//!
//! Both apps are owned by the trusted OAuth-apps owner organization.

use std::future::Future;

use base64::Engine;
use gitvault_core::StorageError;
use sha2::{Digest, Sha256};

use crate::outcome::{Outcome, SetupError, StepReport};

/// lib/apps/privileged/github_cli.rb:8.
pub const CLI_CLIENT_ID: &str = "178c6fc778ccc68e1d6a";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewOauthApp {
    pub name: String,
    pub owner_id: u64,
    pub url: String,
    pub callback_url: String,
    /// `oauth_applications.key`, the client id.
    pub key: String,
    pub domain: Option<String>,
    pub device_flow_enabled: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OauthApp {
    pub id: u64,
    pub app: NewOauthApp,
}

/// A client secret, already hashed.
#[derive(Clone, PartialEq, Eq)]
pub struct ClientSecretHash {
    pub secret_hash: String,
    pub secret_last_eight: String,
    pub creator_id: u64,
}

impl std::fmt::Debug for ClientSecretHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientSecretHash").field("secret_last_eight", &self.secret_last_eight).finish()
    }
}

pub trait OauthAppStore: Send + Sync {
    fn find_by_key<'a>(&'a self, key: &'a str) -> impl Future<Output = Result<Option<OauthApp>, StorageError>> + Send + 'a;
    /// `Conflict` if the key is taken.
    fn create<'a>(&'a self, app: &'a NewOauthApp) -> impl Future<Output = Result<u64, StorageError>> + Send + 'a;
    fn add_client_secret<'a>(
        &'a self,
        app_id: u64,
        secret: &'a ClientSecretHash,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a;
}

/// Gist OAuth settings. `Debug` hides the secret.
#[derive(Clone, PartialEq, Eq)]
pub struct GistConfig {
    pub client_id: String,
    pub secret: String,
    /// `GitVault.gist3_host_name`.
    pub host: String,
}

impl std::fmt::Debug for GistConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GistConfig").field("client_id", &self.client_id).field("host", &self.host).finish()
    }
}

/// `OauthApplicationClientSecret.hash_for`.
pub fn hash_client_secret(secret: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(secret.as_bytes()))
}

fn last_eight(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    chars[chars.len().saturating_sub(8)..].iter().collect()
}

async fn ensure_app<A: OauthAppStore>(store: &A, app: NewOauthApp) -> Result<(u64, Outcome), SetupError> {
    // Lookup by key only, as legacy (`by_key(...).present?`): an existing app
    // is never edited.
    if let Some(existing) = store.find_by_key(&app.key).await? {
        return Ok((existing.id, Outcome::Unchanged));
    }
    Ok((store.create(&app).await?, Outcome::Created))
}

/// db/seeds.rb:173-182.
pub async fn ensure_cli_app<A: OauthAppStore>(store: &A, owner_id: u64) -> Result<StepReport, SetupError> {
    let (_, outcome) = ensure_app(
        store,
        NewOauthApp {
            name: "GitVault CLI".into(),
            owner_id,
            url: "https://cli.gitvault.com".into(),
            callback_url: "http://127.0.0.1/callback".into(),
            key: CLI_CLIENT_ID.into(),
            domain: None,
            device_flow_enabled: true,
        },
    )
    .await?;
    Ok(StepReport::new("oauth app GitVault CLI", outcome, format!("client id {CLI_CLIENT_ID}, device flow")))
}

/// db/seeds.rb:159-171.
pub async fn ensure_gist_app<A: OauthAppStore>(
    store: &A,
    owner_id: u64,
    creator_id: u64,
    gist: Option<&GistConfig>,
) -> Result<StepReport, SetupError> {
    let Some(g) = gist else {
        return Ok(StepReport::new("oauth app Gist", Outcome::Skipped("no Gist client id and secret configured"), ""));
    };
    let (id, outcome) = ensure_app(
        store,
        NewOauthApp {
            name: "Gist".into(),
            owner_id,
            url: format!("http://{}", g.host),
            callback_url: format!("http://{}/auth/gitvault/callback", g.host),
            key: g.client_id.clone(),
            domain: Some(g.host.clone()),
            device_flow_enabled: false,
        },
    )
    .await?;
    if outcome == Outcome::Created {
        let secret = ClientSecretHash {
            secret_hash: hash_client_secret(&g.secret),
            secret_last_eight: last_eight(&g.secret),
            creator_id,
        };
        store.add_client_secret(id, &secret).await?;
    }
    Ok(StepReport::new("oauth app Gist", outcome, format!("client id {}", g.client_id)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_hash_matches_ruby_base64digest() {
        // Digest::SHA256.base64digest("abc")
        assert_eq!(hash_client_secret("abc"), "ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=");
        assert_eq!(last_eight("0123456789"), "23456789");
        assert_eq!(last_eight("abc"), "abc");
        let g = GistConfig { client_id: "id".into(), secret: "hunter2hunter2".into(), host: "gist.test".into() };
        assert!(!format!("{g:?}").contains("hunter2"));
    }
}
