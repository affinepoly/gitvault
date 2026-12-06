//! Deployment settings behind `GET /meta`, `GET /` and `GET /emojis`
//! (`app/api/meta.rb`, `app/api/meta_payloads/*.rb`).

use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use sha2::{Digest, Sha256};

use crate::json::Obj;

/// The SSH host keys (`BABELD_SSH_PUBLIC_KEY_<TYPE>`,
/// `app/api/meta_payloads/ssh_keys.rb`), as `type base64 [comment]`.
#[derive(Clone, Debug, Default)]
pub struct SshPublicKeys {
    pub ed25519: Option<String>,
    pub ecdsa: Option<String>,
    pub rsa: Option<String>,
}

/// `SshKeys.key_of_type`: the first two fields.
fn key_of(k: &Option<String>) -> Option<String> {
    let k = k.as_deref()?;
    let parts: Vec<&str> = k.split_whitespace().take(2).collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

/// `SSHData::PublicKey#fingerprint`: unpadded base64 of the SHA-256 of the
/// key blob. `None` for a key that does not decode.
pub fn fingerprint(key: &str) -> Option<String> {
    let blob = STANDARD.decode(key.split_whitespace().nth(1)?).ok()?;
    Some(STANDARD_NO_PAD.encode(Sha256::digest(&blob)))
}

impl SshPublicKeys {
    /// `SshKeys.supported_keys`: ed25519, ecdsa, rsa.
    pub fn keys(&self) -> Vec<String> {
        [&self.ed25519, &self.ecdsa, &self.rsa].into_iter().filter_map(key_of).collect()
    }

    /// `SshKeyFingerprints.supported_fingerprints`: ecdsa, ed25519, rsa.
    pub fn fingerprints(&self) -> Obj {
        let mut o = Obj::new();
        for (name, k) in [("ECDSA", &self.ecdsa), ("ED25519", &self.ed25519), ("RSA", &self.rsa)] {
            if let Some(f) = key_of(k).and_then(|k| fingerprint(&k)) {
                o.push(format!("SHA256_{name}"), &f);
            }
        }
        o
    }
}

/// Settings of the meta endpoints. The IP lists are the `GitVault.*_ips`
/// configuration of the deployment (legacy reads them per stamp); an empty
/// list is left out of `/meta`, as legacy does.
#[derive(Clone, Debug, Default)]
pub struct MetaSettings {
    /// `GitVault.url`, such as `https://gitvault.com`.
    pub web_base: String,
    /// `GitVault.asset_host_url`; `None` falls back to `web_base`.
    pub asset_base: Option<String>,
    /// `GitVault.enterprise?`: `/meta` then reports only the version.
    pub enterprise_version: Option<String>,
    /// `GitVault.auth.verifiable?`.
    pub verifiable_password_authentication: bool,
    pub ssh_keys: SshPublicKeys,
    pub hooks: Vec<String>,
    pub web: Vec<String>,
    pub api: Vec<String>,
    pub git: Vec<String>,
    pub gitvault_enterprise_importer: Vec<String>,
    pub packages: Vec<String>,
    pub pages: Vec<String>,
    pub importer: Vec<String>,
    pub actions: Vec<String>,
    pub actions_macos: Vec<String>,
    pub dependabot: Vec<String>,
    /// `domains`, in legacy order (website, packages, actions,
    /// actions_inbound, artifact_attestations, storage); empty values are
    /// dropped.
    pub domains: Vec<(String, serde_json::Value)>,
    /// ASCII-armored keychains of the web-flow committer.
    pub commit_signing_keys: Vec<String>,
}

/// The `/meta` payload (`meta.rb:11-55`). Codespaces and Copilot entries are
/// out of scope and never present.
pub fn meta_payload(s: &MetaSettings) -> Obj {
    let mut o = Obj::new().set("verifiable_password_authentication", &s.verifiable_password_authentication);
    if let Some(v) = &s.enterprise_version {
        o.push("installed_version", v);
        return o;
    }
    let fps = s.ssh_keys.fingerprints();
    if !fps.is_empty() {
        o.push("ssh_key_fingerprints", &fps);
    }
    let keys = s.ssh_keys.keys();
    if !keys.is_empty() {
        o.push("ssh_keys", &keys);
    }
    for (k, v) in [
        ("hooks", &s.hooks),
        ("web", &s.web),
        ("api", &s.api),
        ("git", &s.git),
        ("gitvault_enterprise_importer", &s.gitvault_enterprise_importer),
        ("packages", &s.packages),
        ("pages", &s.pages),
        ("importer", &s.importer),
        ("actions", &s.actions),
        ("actions_macos", &s.actions_macos),
        ("dependabot", &s.dependabot),
    ] {
        if !v.is_empty() {
            o.push(k, v);
        }
    }
    let mut domains = Obj::new();
    for (k, v) in &s.domains {
        let empty = match v {
            serde_json::Value::Array(a) => a.is_empty(),
            serde_json::Value::Object(m) => m.is_empty(),
            serde_json::Value::Null => true,
            _ => false,
        };
        if !empty {
            domains.push(k.clone(), v);
        }
    }
    if !domains.is_empty() {
        o.push("domains", &domains);
    }
    if !s.commit_signing_keys.is_empty() {
        o.push("commit_signing_keys", &s.commit_signing_keys);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fingerprints() {
        // The well-known ed25519 host key of github.com and its published fingerprint.
        let k = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl comment";
        assert_eq!(fingerprint(k).as_deref(), Some("+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"));
        let keys = SshPublicKeys { ed25519: Some(k.into()), ..Default::default() };
        assert_eq!(keys.keys(), ["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl"]);
        assert_eq!(serde_json::to_string(&keys.fingerprints()).unwrap(), r#"{"SHA256_ED25519":"+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU"}"#);
    }
}
