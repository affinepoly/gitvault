//! [`SshServer`]: the russh server and the per-connection handler.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use russh::keys::{HashAlg, PrivateKey};
use russh::server::{Auth, ChannelOpenHandle, Msg, PublicKeyOffer, Server, Session, VerifiedPublicKey};
use russh::{Channel, ChannelId, MethodKind, MethodSet};
use tokio::net::TcpListener;

use gitvault_git_transport::transport::valid_protocol_header;

use crate::command::GitCommand;
use crate::session::{Exec, Output};
use crate::{RegisteredKey, SshBackend};

/// The SSH server's settings.
#[derive(Clone)]
pub struct SshSettings {
    /// The host key(s) offered to clients.
    pub host_keys: Vec<PrivateKey>,
    /// The only user name accepted (`git`).
    pub user: String,
    /// A connection with no traffic for this long is closed.
    pub inactivity_timeout: Duration,
}

impl SshSettings {
    /// Settings with `host_key`, user `git` and a ten-minute idle timeout.
    ///
    /// # Parameters:
    /// - `host_key`: the server's host key ([`crate::host_key::HostKey`]).
    pub fn new(host_key: PrivateKey) -> Self {
        Self { host_keys: vec![host_key], user: "git".into(), inactivity_timeout: Duration::from_secs(600) }
    }
}

/// Serves git over SSH; see the crate docs.
pub struct SshServer<B> {
    backend: Arc<B>,
    settings: SshSettings,
}

impl<B: SshBackend> SshServer<B> {
    /// A server over `backend`.
    ///
    /// # Parameters:
    /// - `backend`: the git host's backend.
    /// - `settings`: host keys and connection settings.
    pub fn new(backend: Arc<B>, settings: SshSettings) -> Self {
        Self { backend, settings }
    }

    /// Accepts connections on `listener` until the task is dropped.
    ///
    /// # Parameters:
    /// - `listener`: a bound TCP listener.
    ///
    /// # Errors
    /// When accepting connections fails.
    pub async fn run(self, listener: TcpListener) -> std::io::Result<()> {
        let mut methods = MethodSet::empty();
        methods.push(MethodKind::PublicKey);
        let config = russh::server::Config {
            methods,
            keys: self.settings.host_keys.clone(),
            inactivity_timeout: Some(self.settings.inactivity_timeout),
            auth_rejection_time: Duration::from_millis(500),
            auth_rejection_time_initial: Some(Duration::ZERO),
            max_auth_attempts: 6,
            server_id: russh::SshId::Standard("SSH-2.0-GitVault".into()),
            ..Default::default()
        };
        let mut acceptor = Acceptor { backend: self.backend, user: Arc::from(self.settings.user.as_str()) };
        acceptor.run_on_socket(Arc::new(config), &listener).await
    }
}

/// Makes one [`Connection`] per client.
struct Acceptor<B> {
    backend: Arc<B>,
    user: Arc<str>,
}

impl<B: SshBackend> Server for Acceptor<B> {
    type Handler = Connection<B>;

    fn new_client(&mut self, _peer: Option<SocketAddr>) -> Connection<B> {
        Connection {
            backend: self.backend.clone(),
            user: self.user.clone(),
            key: None,
            channels: HashMap::new(),
            protocol: HashMap::new(),
        }
    }
}

/// One client connection.
struct Connection<B> {
    backend: Arc<B>,
    user: Arc<str>,
    /// The key the client authenticated with.
    key: Option<RegisteredKey>,
    /// Open session channels waiting for their request.
    channels: HashMap<ChannelId, Channel<Msg>>,
    /// `GIT_PROTOCOL` sent with `env` per channel.
    protocol: HashMap<ChannelId, String>,
}

impl<B: SshBackend> Connection<B> {
    /// The registered key behind `public_key`, if it may authenticate.
    async fn lookup(&self, user: &str, public_key: &russh::keys::PublicKey) -> Option<RegisteredKey> {
        if user != &*self.user {
            return None;
        }
        let fingerprint = public_key.fingerprint(HashAlg::Sha256).to_string();
        let fingerprint = fingerprint.strip_prefix("SHA256:").unwrap_or(&fingerprint);
        let found = self.backend.find_key(fingerprint).await?;
        let offered = public_key.to_openssh().ok()?;
        (found.verified && found.matches(&offered)).then_some(found)
    }

    /// Refuses a channel request with a message on stderr.
    fn refuse(&mut self, channel: ChannelId, message: String, session: &mut Session) -> Result<(), russh::Error> {
        session.channel_success(channel)?;
        let mut text = message;
        if !text.ends_with('\n') {
            text.push('\n');
        }
        session.extended_data(channel, 1, text.into_bytes())?;
        session.exit_status_request(channel, 1)?;
        session.eof(channel)?;
        session.close(channel)?;
        self.channels.remove(&channel);
        Ok(())
    }
}

impl<B: SshBackend> russh::server::Handler for Connection<B> {
    type Error = russh::Error;

    async fn auth_publickey_offered(&mut self, user: &str, offer: PublicKeyOffer<'_>) -> Result<Auth, Self::Error> {
        Ok(match self.lookup(user, offer.public_key).await {
            Some(_) => Auth::Accept,
            None => Auth::reject(),
        })
    }

    async fn auth_publickey(&mut self, user: &str, key: VerifiedPublicKey<'_>) -> Result<Auth, Self::Error> {
        match self.lookup(user, key.public_key).await {
            Some(found) => {
                self.backend.key_used(&found).await;
                self.key = Some(found);
                Ok(Auth::Accept)
            }
            None => Ok(Auth::reject()),
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        // A few channels per connection are plenty for git.
        if self.key.is_none() || self.channels.len() >= 4 {
            return Ok(());
        }
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn env_request(
        &mut self,
        channel: ChannelId,
        name: &str,
        value: &str,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        // Only the protocol version request is honoured (protocol v2).
        if name == "GIT_PROTOCOL" && valid_protocol_header(value) {
            self.protocol.insert(channel, value.to_owned());
        }
        Ok(())
    }

    async fn exec_request(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        let Some(key) = self.key.clone() else { return session.channel_failure(channel) };
        let command = match GitCommand::parse(data) {
            Ok(c) => c,
            Err(e) => return self.refuse(channel, e.to_string(), session),
        };
        let Some(ch) = self.channels.remove(&channel) else { return session.channel_failure(channel) };
        session.channel_success(channel)?;
        let protocol = self.protocol.remove(&channel);
        let exec = Exec { backend: self.backend.clone(), key, command, protocol };
        tokio::spawn(async move {
            let (read, write) = ch.split();
            exec.run(read, Output::new(write)).await;
        });
        Ok(())
    }

    async fn shell_request(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        let who = match self.key.as_ref().map(|k| k.owner) {
            Some(crate::KeyOwner::User(id)) => self.backend.login(id).await.unwrap_or_else(|| "there".into()),
            _ => "deploy key".into(),
        };
        let message = format!("Hi {who}! You've successfully authenticated, but GitVault does not provide shell access.");
        self.refuse(channel, message, session)
    }

    async fn pty_request(
        &mut self,
        channel: ChannelId,
        _term: &str,
        _col_width: u32,
        _row_height: u32,
        _pix_width: u32,
        _pix_height: u32,
        _modes: &[(russh::Pty, u32)],
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        session.channel_failure(channel)
    }

    async fn subsystem_request(&mut self, channel: ChannelId, _name: &str, session: &mut Session) -> Result<(), Self::Error> {
        session.channel_failure(channel)
    }

    async fn channel_close(&mut self, channel: ChannelId, _session: &mut Session) -> Result<(), Self::Error> {
        self.channels.remove(&channel);
        self.protocol.remove(&channel);
        Ok(())
    }
}
