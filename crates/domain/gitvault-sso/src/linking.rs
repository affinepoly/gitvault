//! Linking a signed-in user to the identity an IdP vouched for, and the
//! SSO session that follows (legacy `SamlMapper.identity_for_user`,
//! `ExternalIdentity` uniqueness, `external_sessions_dependency.rb`).
//!
//! Order (legacy, without the SCIM email match):
//! 1. the identity already linked to this user under the provider; its
//!    `name_id` follows the IdP, unless another identity holds the new one
//!    (a conflict);
//! 2. an unlinked identity with this `name_id` (SAML) or `external_id`
//!    (OIDC), compared case-insensitively;
//! 3. else a new identity, linked to the user.
//!
//! An identity linked to another user is a conflict (the legacy
//! "duplicate SAML identity" message). Soft-deleted identities are skipped.

use crate::error::SsoError;
use crate::identity::{duplicate_saml_identity_message, ExternalIdentity};
use crate::ids::{IdentityId, ProviderTarget, SessionId, UserId, UserSessionId};
use crate::scim::IdentityFilter;
use crate::session::ExternalIdentitySession;
use crate::store::{IdentityQuery, SsoStore};
use crate::user_data::UserData;

/// What the IdP identified the person by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKey<'a> {
    /// A SAML `NameID`.
    NameId(&'a str),
    /// An OIDC linking claim, stored as the external id.
    ExternalId(&'a str),
}

/// The person signing in.
#[derive(Clone, Copy, Debug)]
pub struct Linkee<'a> {
    /// The signed-in user.
    pub user: UserId,
    /// Their login, for the conflict message.
    pub login: &'a str,
}

/// Links identities and starts SSO sessions.
pub struct IdentityLinker;

impl IdentityLinker {
    fn matches(i: &ExternalIdentity, key: LinkKey<'_>) -> bool {
        let eq = |v: &Option<String>, k: &str| v.as_deref().is_some_and(|v| v.eq_ignore_ascii_case(k));
        match key {
            LinkKey::NameId(n) => eq(&i.name_id, n),
            LinkKey::ExternalId(x) => eq(&i.external_id, x),
        }
    }

    /// Finds or creates the user's identity for this IdP answer.
    ///
    /// # Parameters:
    /// - `store`: the identity store.
    /// - `target`: the provider.
    /// - `who`: the signed-in user.
    /// - `key`: the IdP's identifier for the person.
    /// - `data`: the IdP's attributes (stored as SAML data).
    /// - `help_url`: the documentation base for the conflict message.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The linked identity, or the conflict message to show.
    ///
    /// # Errors
    /// When the store fails.
    #[allow(clippy::too_many_arguments)]
    pub async fn link<S: SsoStore>(
        store: &S,
        target: ProviderTarget,
        who: Linkee<'_>,
        key: LinkKey<'_>,
        data: UserData,
        help_url: &str,
        now: i64,
    ) -> Result<Result<ExternalIdentity, String>, SsoError> {
        let key_text = match key {
            LinkKey::NameId(n) | LinkKey::ExternalId(n) => n,
        };
        let query = match key {
            LinkKey::NameId(n) => IdentityQuery::NameId(n.to_owned()),
            LinkKey::ExternalId(x) => IdentityQuery::Filter(IdentityFilter::ExternalId(x.to_owned())),
        };
        let holders: Vec<ExternalIdentity> =
            store.identities(target, query).await?.into_iter().filter(|i| i.deleted_at.is_none() && Self::matches(i, key)).collect();
        let own = store.identities(target, IdentityQuery::User(who.user)).await?.into_iter().find(|i| i.deleted_at.is_none());
        let conflict = |previous: Option<&str>, taken: bool| {
            duplicate_saml_identity_message(target, help_url, Some(who.login), previous, key_text, taken)
        };

        let mut identity = if let Some(own) = own {
            if holders.iter().any(|h| h.id != own.id) {
                return Ok(Err(conflict(own.name_id.as_deref(), true)));
            }
            own
        } else if let Some(h) = holders.into_iter().next() {
            if h.user.is_some_and(|u| u != who.user) {
                return Ok(Err(conflict(None, true)));
            }
            h
        } else {
            let mut fresh = ExternalIdentity::new(target);
            fresh.user = Some(who.user);
            fresh.created_at = now;
            fresh
        };
        identity.user = Some(who.user);
        match key {
            LinkKey::NameId(n) => identity.name_id = Some(n.to_owned()),
            LinkKey::ExternalId(x) => identity.external_id = Some(x.to_owned()),
        }
        identity.saml = data;
        identity.updated_at = now;
        identity.truncate_columns();
        if identity.id == IdentityId(0) {
            identity = store.insert_identity(identity).await?;
        } else {
            store.update_identity(identity.clone()).await?;
        }
        Ok(Ok(identity))
    }

    /// Records an SSO session for a browser session and identity.
    ///
    /// # Parameters:
    /// - `store`: the identity store.
    /// - `identity`: the linked identity.
    /// - `user_session`: the browser session.
    /// - `expires_at`: Unix seconds.
    /// - `now`: Unix seconds.
    ///
    /// # Returns
    /// The stored session.
    ///
    /// # Errors
    /// When the store fails.
    pub async fn start_session<S: SsoStore>(
        store: &S,
        identity: IdentityId,
        user_session: UserSessionId,
        expires_at: i64,
        now: i64,
    ) -> Result<ExternalIdentitySession, SsoError> {
        Ok(store
            .insert_session(ExternalIdentitySession {
                id: SessionId(0),
                user_session_id: user_session,
                external_identity_id: identity,
                expires_at,
                created_at: now,
            })
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::OrgId;
    use crate::memory::MemSso;

    const T: ProviderTarget = ProviderTarget::Org(OrgId(1));

    fn who(id: u64) -> Linkee<'static> {
        Linkee { user: UserId(id), login: if id == 1 { "mona" } else { "hubot" } }
    }

    #[tokio::test]
    async fn links_once_and_refuses_someone_elses_name_id() {
        let s = MemSso::new();
        let a = IdentityLinker::link(&s, T, who(1), LinkKey::NameId("mona@idp"), UserData::default(), "https://docs", 1).await.unwrap().unwrap();
        assert_eq!((a.user, a.name_id.as_deref()), (Some(UserId(1)), Some("mona@idp")));
        // Same person again, different case: the same identity.
        let b = IdentityLinker::link(&s, T, who(1), LinkKey::NameId("MONA@idp"), UserData::default(), "https://docs", 2).await.unwrap().unwrap();
        assert_eq!(a.id, b.id);
        // Another user presenting mona's NameID.
        let c = IdentityLinker::link(&s, T, who(2), LinkKey::NameId("mona@idp"), UserData::default(), "https://docs", 3).await.unwrap();
        assert!(c.unwrap_err().contains("already linked to a different GitVault user account"));
        // Mona's NameID changes at the IdP: the link follows.
        let d = IdentityLinker::link(&s, T, who(1), LinkKey::NameId("mona.lisa@idp"), UserData::default(), "https://docs", 4).await.unwrap().unwrap();
        assert_eq!((d.id, d.name_id.as_deref()), (a.id, Some("mona.lisa@idp")));
        // Hubot links its own; then mona cannot take hubot's.
        IdentityLinker::link(&s, T, who(2), LinkKey::NameId("hubot@idp"), UserData::default(), "https://docs", 5).await.unwrap().unwrap();
        let e = IdentityLinker::link(&s, T, who(1), LinkKey::NameId("hubot@idp"), UserData::default(), "https://docs", 6).await.unwrap();
        assert!(e.unwrap_err().starts_with("Your GitVault user account @mona is currently linked to the 'mona.lisa@idp' SAML identity."));
    }

    #[tokio::test]
    async fn an_unlinked_provisioned_identity_is_claimed() {
        let s = MemSso::new();
        let mut pre = ExternalIdentity::new(T);
        pre.external_id = Some("oid-7".into());
        let pre = s.insert_identity(pre).await.unwrap();
        let got = IdentityLinker::link(&s, T, who(1), LinkKey::ExternalId("oid-7"), UserData::default(), "", 1).await.unwrap().unwrap();
        assert_eq!((got.id, got.user), (pre.id, Some(UserId(1))));
    }
}
