//! Provisioning and enforcement over the in-memory adapters.

use gitvault_orgs::{Business, BusinessId, MemOrgStore, MemberRole, OrgId, OrgStore, Organization, UserId};
use gitvault_sso::credential::{CredentialAuthorization, CredentialRef, ResourceVisibility};
use gitvault_sso::enforcement::{check_credential, unauthorized_org_ids, CredentialCheck, SsoCaller, SsoCredential, SsoDecision};
use gitvault_sso::memory::{MemAuthorizationRequests, MemDirectory, MemFacts, MemInvitations, MemSso};
use gitvault_sso::provider::SamlProvider;
use gitvault_sso::provisioning::{Env, Reason};
use gitvault_sso::store::{InviteError, OrgFacts, SsoStore};
use gitvault_sso::{CredentialAuthorizationId, Json, ProviderId, ProviderTarget, UserData};

const CERT: &str = "-----BEGIN CERTIFICATE-----
MIICEDCCAXmgAwIBAgIUN5WByU/0X6uq65agdzsD4+ze4fkwDQYJKoZIhvcNAQEL
BQAwGjEYMBYGA1UEAwwPaWRwLmV4YW1wbGUuY29tMB4XDTI2MTIwNjE0NTQwMloX
DTM2MTIwMzE0NTQwMlowGjEYMBYGA1UEAwwPaWRwLmV4YW1wbGUuY29tMIGfMA0G
CSqGSIb3DQEBAQUAA4GNADCBiQKBgQDeLs4ZXHgucprsN0HV+M+U84+4RYzCtjbl
YzWf8zsZYah5/TP402/lSOVN8qo4mGzHGWYqQ/BfEyVYvo9Ps2kO8xmHbzuvxj63
9UqTzSW8ZyIjt3mzWhPnUgpdxS3jzjIl0n9uHVSnwUeJnIXj72+0wvJi1diXXxkP
Iu2gedZKOwIDAQABo1MwUTAdBgNVHQ4EFgQUF+miDfpyOuMa+N9DzLdxipq2xNww
HwYDVR0jBBgwFoAUF+miDfpyOuMa+N9DzLdxipq2xNwwDwYDVR0TAQH/BAUwAwEB
/zANBgkqhkiG9w0BAQsFAAOBgQAh01EKQF5c7MTrJ5nP52mHzwKwcwFmr/TTGLW2
izO/ovfV32GgapUSg72+RJ2Lxz1mxmQ23UzbI1DTl0KRE1iFcbCfxxWJtezXRTri
XxP1XGW68oi6P6aZ4pS1SHSZzv5O04zdPY0J0W1dvRPNDUYc9Tr/lGFYC0gMC+tX
U5DigQ==
-----END CERTIFICATE-----";

struct World {
    sso: MemSso,
    orgs: MemOrgStore,
    facts: MemFacts,
    dir: MemDirectory,
    inv: MemInvitations,
}

impl World {
    async fn new() -> Self {
        let w = World {
            sso: MemSso::new(),
            orgs: MemOrgStore::default(),
            facts: MemFacts::default(),
            dir: MemDirectory::default(),
            inv: MemInvitations::default(),
        };
        let mut org = Organization::new(OrgId(10), "acme", UserId(1));
        org.add_member(UserId(2), MemberRole::Member).unwrap();
        w.orgs.create_org(&org).await.unwrap();
        w.facts.set_org(OrgId(10), OrgFacts { business_plus: true, soft_deleted: false });
        w.dir.add(UserId(1), "owner", None);
        w.dir.add(UserId(2), "mona", Some("Mona Lisa"));
        w.sso
            .save_provider(SamlProvider::new(ProviderId(1), ProviderTarget::Org(OrgId(10)), "https://idp.example.com", CERT, 0))
            .await
            .unwrap();
        w
    }

    fn env(&self) -> Env<'_, MemSso, MemOrgStore, MemFacts, MemDirectory, MemInvitations> {
        Env { store: &self.sso, orgs: &self.orgs, facts: &self.facts, directory: &self.dir, invitations: &self.inv, now: 1000 }
    }
}

fn data(s: &str) -> UserData {
    UserData::load_scim_user(&Json::parse(s).unwrap()).unwrap()
}

#[tokio::test]
async fn org_provision_invites_and_rejects_duplicates() {
    let w = World::new().await;
    let p = w.env().org_provision_and_invite(OrgId(10), data(r#"{"userName":"m@x.io","externalId":"e1"}"#), UserId(1)).await.unwrap();
    assert_eq!(p.identity.user_name.as_deref(), Some("m@x.io"));
    assert_eq!(w.inv.sent.lock().unwrap().len(), 1);

    // Same external id: the identity is found and updated, not duplicated.
    w.env().org_provision_and_invite(OrgId(10), data(r#"{"userName":"m@x.io","externalId":"e1"}"#), UserId(1)).await.unwrap();
    assert_eq!(w.sso.identity_count(), 1);

    // Same user name, other external id: 409 with the legacy message.
    let f = w.env().org_provision_and_invite(OrgId(10), data(r#"{"userName":"M@x.io","externalId":"e2"}"#), UserId(1)).await.unwrap_err();
    assert_eq!(f.status(), 409);
    assert_eq!(f.messages(), ["External login 'M@x.io' is already linked to @'s account."]);
    assert_eq!(w.sso.identity_count(), 1);
}

#[tokio::test]
async fn failed_invitation_rolls_back() {
    let w = World::new().await;
    *w.inv.fail_next.lock().unwrap() = Some(InviteError::NoSeats);
    let f = w.env().org_provision_and_invite(OrgId(10), data(r#"{"userName":"n@x.io"}"#), UserId(1)).await.unwrap_err();
    assert_eq!(f.status(), 403);
    assert!(f.has(Reason::TargetAtSeatLimit));
    assert_eq!(f.messages()[0], "Unable to provision user. The organization acme has no available seats. Purchase more seats and try again.");
    assert_eq!(w.sso.identity_count(), 0);
}

#[tokio::test]
async fn deprovision_removes_member_and_authorizations() {
    let w = World::new().await;
    let p = w.env().org_provision_and_invite(OrgId(10), data(r#"{"userName":"mona"}"#), UserId(1)).await.unwrap();
    let mut i = p.identity.clone();
    i.user = Some(UserId(2));
    w.sso.update_identity(i).await.unwrap();
    w.sso.insert_credential_authorization(auth(UserId(2), OrgId(10), 7)).await.unwrap();

    let f = w.env().org_deprovision(OrgId(10), p.identity.guid.as_str(), UserId(2)).await.unwrap_err();
    assert!(f.has(Reason::Forbidden));

    let d = w.env().org_deprovision(OrgId(10), p.identity.guid.as_str(), UserId(1)).await.unwrap();
    assert!(d.destroyed);
    assert_eq!(w.orgs.get_org(OrgId(10)).await.unwrap().member_role(UserId(2)), None);
    assert!(w.sso.credential_authorizations(OrgId(10)).await.unwrap().is_empty());
    let f = w.env().org_deprovision(OrgId(10), p.identity.guid.as_str(), UserId(1)).await.unwrap_err();
    assert_eq!(f.status(), 404);
}

fn auth(actor: UserId, org: OrgId, token: u64) -> CredentialAuthorization {
    CredentialAuthorization {
        id: CredentialAuthorizationId(0),
        org,
        credential: CredentialRef::OauthAccess(token),
        actor,
        is_application: false,
        token_last_eight: None,
        fingerprint_sha256: None,
        expires_at: None,
        created_at: 0,
        updated_at: 0,
        revoked_at: None,
        revoked_by: None,
    }
}

#[tokio::test]
async fn credential_rule() {
    let w = World::new().await;
    let mut p = w.sso.provider(ProviderTarget::Org(OrgId(10))).await.unwrap().unwrap();
    p.enforced = true;
    w.sso.save_provider(p).await.unwrap();
    let org = w.orgs.get_org(OrgId(10)).await.unwrap();
    let caller = SsoCaller::Token(SsoCredential {
        reference: CredentialRef::OauthAccess(7),
        personal_access_token: true,
        saml_enforceable: true,
    });
    let check = CredentialCheck {
        org: &org,
        user: UserId(2),
        caller: &caller,
        resource: ResourceVisibility::None,
        web_base: "https://gitvault.com",
        owner_name: "acme",
        now: 0,
    };
    let d = check_credential(&w.sso, &w.orgs, &w.facts, &MemAuthorizationRequests, &check).await.unwrap();
    assert_eq!(
        d,
        SsoDecision::Forbidden {
            header: "required; url=https://gitvault.com/orgs/acme/sso?authorization_request=Organization%3A10%3A10%3A2".into(),
            message: "Resource protected by organization SAML enforcement. You must grant your Personal Access token access to this organization.".into(),
        }
    );
    assert_eq!(
        unauthorized_org_ids(&w.sso, &w.orgs, &w.facts, UserId(2), &[OrgId(10)], &caller, 0).await.unwrap(),
        [OrgId(10)]
    );

    let mut a = w.sso.insert_credential_authorization(auth(UserId(2), OrgId(10), 7)).await.unwrap();
    let d = check_credential(&w.sso, &w.orgs, &w.facts, &MemAuthorizationRequests, &check).await.unwrap();
    assert_eq!(d, SsoDecision::Allow);

    a.revoked_by = Some(UserId(1));
    w.sso.update_credential_authorization(a).await.unwrap();
    let SsoDecision::Forbidden { header, message } =
        check_credential(&w.sso, &w.orgs, &w.facts, &MemAuthorizationRequests, &check).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(header, "required");
    assert!(message.ends_with("Your token's access was revoked. Please generate a new Personal Access token and grant it access to this organization."));

    // Not a member: not enforced.
    let outsider = CredentialCheck { user: UserId(99), ..check };
    assert_eq!(check_credential(&w.sso, &w.orgs, &w.facts, &MemAuthorizationRequests, &outsider).await.unwrap(), SsoDecision::Allow);
}

#[tokio::test]
async fn enterprise_saml_owns_member_orgs() {
    let w = World::new().await;
    let mut b = Business::new(BusinessId(5), "Acme Inc", "acme-inc", UserId(1)).unwrap();
    b.organizations.insert(OrgId(10));
    w.orgs.create_business(&b).await.unwrap();
    let mut org = w.orgs.get_org(OrgId(10)).await.unwrap();
    org.business = Some(BusinessId(5));
    w.orgs.update_org(&org).await.unwrap();
    w.sso
        .save_provider(SamlProvider::new(ProviderId(2), ProviderTarget::Business(BusinessId(5)), "https://idp.example.com", CERT, 0))
        .await
        .unwrap();
    let caller = SsoCaller::Other;
    let check = CredentialCheck {
        org: &org,
        user: UserId(2),
        caller: &caller,
        resource: ResourceVisibility::Internal,
        web_base: "",
        owner_name: "acme-inc",
        now: 0,
    };
    let SsoDecision::Forbidden { message, .. } =
        check_credential(&w.sso, &w.orgs, &w.facts, &MemAuthorizationRequests, &check).await.unwrap()
    else {
        panic!()
    };
    assert!(message.ends_with("granted access to an organization within this enterprise."));
}
