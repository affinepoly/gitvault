//! In-memory adapters for tests and development.

use std::collections::{BTreeMap, HashMap};
use std::future::{ready, Future};
use std::sync::Mutex;

use gitvault_core::StorageError;

use crate::credential::{CredentialAuthorization, CredentialFacts, CredentialRef};
use crate::group::ExternalGroup;
use crate::identity::ExternalIdentity;
use crate::ids::{
    BusinessId, CredentialAuthorizationId, GroupId, Guid, IdentityId, OrgId, ProviderTarget, SessionId, UserId,
};
use crate::provider::SamlProvider;
use crate::scim::{ci_eq, GroupFilter, IdentityFilter};
use crate::session::ExternalIdentitySession;
use crate::store::{
    AccountFacts, AuthorizationRequests, BusinessFacts, CredentialDirectory, Directory, IdentityQuery, InviteError,
    Invitations, OrgFacts, SsoStore,
};

/// A deterministic GUID for the n-th row.
pub fn guid_for(kind: u8, n: u64) -> Guid {
    Guid(format!("{kind:08x}-0000-4000-8000-{n:012x}"))
}

#[derive(Default)]
struct State {
    providers: BTreeMap<ProviderTarget, SamlProvider>,
    identities: BTreeMap<IdentityId, ExternalIdentity>,
    groups: BTreeMap<GroupId, ExternalGroup>,
    auths: BTreeMap<CredentialAuthorizationId, CredentialAuthorization>,
    sessions: BTreeMap<SessionId, ExternalIdentitySession>,
    next: u64,
    fail_next: Option<StorageError>,
}

#[derive(Default)]
pub struct MemSso {
    state: Mutex<State>,
}

impl MemSso {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next store call fails with `err`.
    pub fn fail_next(&self, err: StorageError) {
        self.state.lock().unwrap().fail_next = Some(err);
    }

    fn run<T: Send>(&self, f: impl FnOnce(&mut State) -> Result<T, StorageError>) -> impl Future<Output = Result<T, StorageError>> + Send {
        let mut s = self.state.lock().unwrap();
        let r = match s.fail_next.take() {
            Some(e) => Err(e),
            None => f(&mut s),
        };
        ready(r)
    }

    pub fn identity_count(&self) -> usize {
        self.state.lock().unwrap().identities.len()
    }
}

fn next(s: &mut State) -> u64 {
    s.next += 1;
    s.next
}

fn matches_identity(i: &ExternalIdentity, q: &IdentityQuery) -> bool {
    let col = |v: &Option<String>, want: &str| v.as_deref().is_some_and(|v| ci_eq(v, want));
    match q {
        IdentityQuery::All => true,
        IdentityQuery::User(u) => i.user == Some(*u),
        IdentityQuery::NameId(n) => col(&i.name_id, n),
        IdentityQuery::Filter(IdentityFilter::Guid(g)) => ci_eq(i.guid.as_str(), g),
        IdentityQuery::Filter(IdentityFilter::ExternalId(x)) => col(&i.external_id, x),
        IdentityQuery::Filter(IdentityFilter::UserName(u)) => col(&i.user_name, u),
        IdentityQuery::Filter(IdentityFilter::Attribute { name, value }) => {
            i.scim.fetch_all(name).any(|a| ci_eq(&a.value.to_ruby_s(), value))
        }
    }
}

fn matches_group(g: &ExternalGroup, f: &Option<GroupFilter>) -> bool {
    match f {
        None => true,
        Some(GroupFilter::Guid(x)) => ci_eq(g.guid.as_str(), x),
        Some(GroupFilter::ExternalId(x)) => ci_eq(&g.external_id, x),
        Some(GroupFilter::DisplayName(x)) => ci_eq(&g.display_name, x),
        Some(GroupFilter::Unsupported) => false,
    }
}

impl SsoStore for MemSso {
    fn provider(&self, target: ProviderTarget) -> impl Future<Output = Result<Option<SamlProvider>, StorageError>> + Send + '_ {
        self.run(move |s| Ok(s.providers.get(&target).cloned()))
    }

    fn save_provider(&self, provider: SamlProvider) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.run(move |s| {
            s.providers.insert(provider.target, provider);
            Ok(())
        })
    }

    fn delete_provider(&self, target: ProviderTarget) -> impl Future<Output = Result<bool, StorageError>> + Send + '_ {
        self.run(move |s| {
            let removed = s.providers.remove(&target).is_some();
            s.identities.retain(|_, i| i.provider != target);
            s.groups.retain(|_, g| g.provider != target);
            Ok(removed)
        })
    }

    fn identities(
        &self,
        target: ProviderTarget,
        query: IdentityQuery,
    ) -> impl Future<Output = Result<Vec<ExternalIdentity>, StorageError>> + Send + '_ {
        self.run(move |s| {
            Ok(s.identities.values().filter(|i| i.provider == target && matches_identity(i, &query)).cloned().collect())
        })
    }

    fn identity_by_guid<'a>(
        &'a self,
        target: ProviderTarget,
        guid: &'a str,
    ) -> impl Future<Output = Result<Option<ExternalIdentity>, StorageError>> + Send + 'a {
        self.run(move |s| Ok(s.identities.values().find(|i| i.provider == target && ci_eq(i.guid.as_str(), guid)).cloned()))
    }

    fn identities_by_ids<'a>(
        &'a self,
        ids: &'a [IdentityId],
    ) -> impl Future<Output = Result<Vec<ExternalIdentity>, StorageError>> + Send + 'a {
        self.run(move |s| Ok(ids.iter().filter_map(|id| s.identities.get(id).cloned()).collect()))
    }

    fn insert_identity(
        &self,
        mut identity: ExternalIdentity,
    ) -> impl Future<Output = Result<ExternalIdentity, StorageError>> + Send + '_ {
        self.run(move |s| {
            let n = next(s);
            identity.id = IdentityId(n);
            identity.guid = guid_for(1, n);
            s.identities.insert(identity.id, identity.clone());
            Ok(identity)
        })
    }

    fn update_identity(&self, identity: ExternalIdentity) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.run(move |s| {
            s.identities.insert(identity.id, identity);
            Ok(())
        })
    }

    fn delete_identity(&self, id: IdentityId) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.run(move |s| {
            s.identities.remove(&id);
            s.sessions.retain(|_, x| x.external_identity_id != id);
            for g in s.groups.values_mut() {
                g.members.retain(|m| *m != id);
            }
            Ok(())
        })
    }

    fn groups(
        &self,
        target: ProviderTarget,
        filter: Option<GroupFilter>,
    ) -> impl Future<Output = Result<Vec<ExternalGroup>, StorageError>> + Send + '_ {
        self.run(move |s| Ok(s.groups.values().filter(|g| g.provider == target && matches_group(g, &filter)).cloned().collect()))
    }

    fn group_by_guid<'a>(
        &'a self,
        target: ProviderTarget,
        guid: &'a str,
    ) -> impl Future<Output = Result<Option<ExternalGroup>, StorageError>> + Send + 'a {
        self.run(move |s| Ok(s.groups.values().find(|g| g.provider == target && ci_eq(g.guid.as_str(), guid)).cloned()))
    }

    fn insert_group(&self, mut group: ExternalGroup) -> impl Future<Output = Result<ExternalGroup, StorageError>> + Send + '_ {
        self.run(move |s| {
            if s.groups.values().any(|g| g.provider == group.provider && ci_eq(&g.external_id, &group.external_id)) {
                return Err(StorageError::Conflict { table: "external_groups" });
            }
            let n = next(s);
            group.id = GroupId(n);
            group.guid = guid_for(2, n);
            s.groups.insert(group.id, group.clone());
            Ok(group)
        })
    }

    fn update_group(&self, group: ExternalGroup) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.run(move |s| {
            s.groups.insert(group.id, group);
            Ok(())
        })
    }

    fn credential_authorizations(
        &self,
        org: OrgId,
    ) -> impl Future<Output = Result<Vec<CredentialAuthorization>, StorageError>> + Send + '_ {
        self.run(move |s| Ok(s.auths.values().filter(|a| a.org == org).cloned().collect()))
    }

    fn authorizations_for_credential<'a>(
        &'a self,
        credential: &'a CredentialRef,
    ) -> impl Future<Output = Result<Vec<CredentialAuthorization>, StorageError>> + Send + 'a {
        self.run(move |s| Ok(s.auths.values().filter(|a| a.credential == *credential).cloned().collect()))
    }

    fn credential_authorization(
        &self,
        id: CredentialAuthorizationId,
    ) -> impl Future<Output = Result<Option<CredentialAuthorization>, StorageError>> + Send + '_ {
        self.run(move |s| Ok(s.auths.get(&id).cloned()))
    }

    fn insert_credential_authorization(
        &self,
        mut auth: CredentialAuthorization,
    ) -> impl Future<Output = Result<CredentialAuthorization, StorageError>> + Send + '_ {
        self.run(move |s| {
            auth.id = CredentialAuthorizationId(next(s));
            s.auths.insert(auth.id, auth.clone());
            Ok(auth)
        })
    }

    fn update_credential_authorization(
        &self,
        auth: CredentialAuthorization,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + '_ {
        self.run(move |s| {
            s.auths.insert(auth.id, auth);
            Ok(())
        })
    }

    fn delete_credential_authorizations<'a>(
        &'a self,
        actor: UserId,
        orgs: &'a [OrgId],
    ) -> impl Future<Output = Result<usize, StorageError>> + Send + 'a {
        self.run(move |s| {
            let before = s.auths.len();
            s.auths.retain(|_, a| !(a.actor == actor && orgs.contains(&a.org)));
            Ok(before - s.auths.len())
        })
    }

    fn sessions(
        &self,
        identity: IdentityId,
    ) -> impl Future<Output = Result<Vec<ExternalIdentitySession>, StorageError>> + Send + '_ {
        self.run(move |s| Ok(s.sessions.values().filter(|x| x.external_identity_id == identity).cloned().collect()))
    }

    fn insert_session(
        &self,
        mut session: ExternalIdentitySession,
    ) -> impl Future<Output = Result<ExternalIdentitySession, StorageError>> + Send + '_ {
        self.run(move |s| {
            session.id = SessionId(next(s));
            s.sessions.insert(session.id, session.clone());
            Ok(session)
        })
    }
}

/// Account facts set by tests. Unknown accounts get the defaults.
#[derive(Default)]
pub struct MemFacts {
    pub orgs: Mutex<HashMap<OrgId, OrgFacts>>,
    pub businesses: Mutex<HashMap<BusinessId, BusinessFacts>>,
}

impl MemFacts {
    pub fn set_org(&self, org: OrgId, f: OrgFacts) {
        self.orgs.lock().unwrap().insert(org, f);
    }

    pub fn set_business(&self, b: BusinessId, f: BusinessFacts) {
        self.businesses.lock().unwrap().insert(b, f);
    }
}

impl AccountFacts for MemFacts {
    fn org(&self, org: OrgId) -> impl Future<Output = Result<OrgFacts, StorageError>> + Send + '_ {
        ready(Ok(self.orgs.lock().unwrap().get(&org).copied().unwrap_or_default()))
    }

    fn business(&self, business: BusinessId) -> impl Future<Output = Result<BusinessFacts, StorageError>> + Send + '_ {
        ready(Ok(self.businesses.lock().unwrap().get(&business).copied().unwrap_or_default()))
    }
}

/// Users by id: login and display name.
#[derive(Default)]
pub struct MemDirectory {
    users: Mutex<BTreeMap<UserId, (String, Option<String>)>>,
}

impl MemDirectory {
    pub fn add(&self, user: UserId, login: &str, name: Option<&str>) {
        self.users.lock().unwrap().insert(user, (login.into(), name.map(str::to_owned)));
    }
}

impl Directory for MemDirectory {
    fn login(&self, user: UserId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_ {
        ready(Ok(self.users.lock().unwrap().get(&user).map(|u| u.0.clone())))
    }

    fn display_name(&self, user: UserId) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + '_ {
        ready(Ok(self.users.lock().unwrap().get(&user).map(|u| u.1.clone().unwrap_or_else(|| u.0.clone()))))
    }

    fn user_by_login<'a>(&'a self, login: &'a str) -> impl Future<Output = Result<Option<UserId>, StorageError>> + Send + 'a {
        ready(Ok(self.users.lock().unwrap().iter().find(|(_, u)| u.0.eq_ignore_ascii_case(login)).map(|(id, _)| *id)))
    }
}

/// A recorded invitation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SentInvitation {
    pub org: OrgId,
    pub email: String,
    pub inviter: UserId,
    pub identity: Guid,
    pub cancelled: bool,
}

#[derive(Default)]
pub struct MemInvitations {
    pub sent: Mutex<Vec<SentInvitation>>,
    /// The next invite fails with this.
    pub fail_next: Mutex<Option<InviteError>>,
}

impl Invitations for MemInvitations {
    fn invite_identity<'a>(
        &'a self,
        org: OrgId,
        email: &'a str,
        inviter: UserId,
        identity: &'a Guid,
    ) -> impl Future<Output = Result<(), InviteError>> + Send + 'a {
        if let Some(e) = self.fail_next.lock().unwrap().take() {
            return ready(Err(e));
        }
        self.sent.lock().unwrap().push(SentInvitation {
            org,
            email: email.into(),
            inviter,
            identity: identity.clone(),
            cancelled: false,
        });
        ready(Ok(()))
    }

    fn pending_identity_invitation<'a>(
        &'a self,
        org: OrgId,
        identity: &'a Guid,
    ) -> impl Future<Output = Result<Option<String>, StorageError>> + Send + 'a {
        let sent = self.sent.lock().unwrap();
        ready(Ok(sent.iter().rev().find(|i| i.org == org && i.identity == *identity && !i.cancelled).map(|i| i.email.clone())))
    }

    fn cancel_pending<'a>(
        &'a self,
        org: OrgId,
        _user: Option<UserId>,
        emails: &'a [String],
        identity: &'a Guid,
        _actor: UserId,
    ) -> impl Future<Output = Result<(), StorageError>> + Send + 'a {
        for i in self.sent.lock().unwrap().iter_mut() {
            if i.org == org && (i.identity == *identity || emails.iter().any(|e| e.eq_ignore_ascii_case(&i.email))) {
                i.cancelled = true;
            }
        }
        ready(Ok(()))
    }
}

/// `"<owner>:<org>:<actor>"` tokens.
#[derive(Default)]
pub struct MemAuthorizationRequests;

impl AuthorizationRequests for MemAuthorizationRequests {
    fn generate(&self, org: OrgId, target: ProviderTarget, _credential: &CredentialRef, actor: UserId) -> String {
        let owner = match target {
            ProviderTarget::Org(o) => format!("Organization:{}", o.0),
            ProviderTarget::Business(b) => format!("Business:{}", b.0),
        };
        format!("{owner}:{}:{}", org.0, actor.0)
    }
}

#[derive(Default)]
pub struct MemCredentialDirectory {
    pub facts: Mutex<HashMap<CredentialRef, CredentialFacts>>,
}

impl CredentialDirectory for MemCredentialDirectory {
    fn facts<'a>(
        &'a self,
        credential: &'a CredentialRef,
    ) -> impl Future<Output = Result<CredentialFacts, StorageError>> + Send + 'a {
        ready(Ok(self.facts.lock().unwrap().get(credential).cloned().unwrap_or_default()))
    }
}
