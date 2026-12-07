//! Integration tests for `MysqlSsoStore` (the legacy SAML tables) against a
//! real MySQL 8.
//!
//! Ignored by default. Run with:
//! `GITVAULT_TEST_MYSQL_URL=mysql://user:pass@127.0.0.1:3306/gitvault_test \
//!  cargo test -p gitvault-store-mysql --test sso_saml -- --ignored --test-threads=1`
//! Running them without the URL fails, so a skipped run never looks like a pass.
//! The database must be disposable: the fixture recreates the tables of
//! `schemas/sso/0002_saml_identities.sql`.

use gitvault_core::StorageError;
use gitvault_sso::credential::{CredentialAuthorization, CredentialRef};
use gitvault_sso::group::ExternalGroup;
use gitvault_sso::identity::ExternalIdentity;
use gitvault_sso::ids::{BusinessId, CredentialAuthorizationId, IdentityId, OrgId, ProviderId, ProviderTarget, SessionId, UserId, UserSessionId};
use gitvault_sso::json::Json;
use gitvault_sso::provider::{DigestMethod, SamlProvider, ScimProvisioningState, SignatureMethod};
use gitvault_sso::scim::{GroupFilter, IdentityFilter};
use gitvault_sso::session::ExternalIdentitySession;
use gitvault_sso::store::{IdentityQuery, SsoStore};
use gitvault_sso::user_data::{Attr, UserData};
use gitvault_store_mysql::sso::MysqlSsoStore;
use sqlx::mysql::MySqlPoolOptions;

mod common;

const SCHEMA: &str = include_str!("../../../../schemas/sso/0002_saml_identities.sql");
const ORG: ProviderTarget = ProviderTarget::Org(OrgId(10));
const BIZ: ProviderTarget = ProviderTarget::Business(BusinessId(5));

fn url() -> String {
    std::env::var("GITVAULT_TEST_MYSQL_URL").expect("GITVAULT_TEST_MYSQL_URL must be set to run the MySQL integration tests")
}

async fn store() -> MysqlSsoStore {
    let pool = MySqlPoolOptions::new().max_connections(8).connect(&url()).await.expect("connect");
    common::reset(&pool, &[SCHEMA]).await;
    MysqlSsoStore::new(pool)
}

fn identity(target: ProviderTarget, user: u64, external: &str) -> ExternalIdentity {
    let mut i = ExternalIdentity::new(target);
    i.user = Some(UserId(user));
    i.external_id = Some(external.into());
    i.user_name = Some(format!("{external}@example.com"));
    i.created_at = 1_700_000_000;
    i.updated_at = 1_700_000_000;
    i.scim = UserData::new(vec![
        Attr::new("userName", format!("{external}@example.com")),
        Attr {
            name: "emails".into(),
            value: Json::str(format!("{external}@example.com")),
            metadata: vec![("primary".into(), Json::Bool(true)), ("type".into(), Json::str("work"))],
        },
        Attr::new("description", "x".repeat(300)),
    ]);
    i.saml = UserData::new(vec![Attr::new("NameID", external)]);
    i
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn providers_identities_groups_round_trip() {
    let s = store().await;
    assert_eq!(s.provider(ORG).await.unwrap(), None);
    // No provider: identities cannot be stored and none are listed.
    assert!(matches!(s.insert_identity(identity(ORG, 1, "a")).await, Err(StorageError::Other(_))));
    assert!(s.identities(ORG, IdentityQuery::All).await.unwrap().is_empty());

    let mut org = SamlProvider::new(ProviderId(0), ORG, "https://idp.example.com/sso", "CERT", 1_700_000_000);
    org.enforced = true;
    org.session_length_in_minutes = Some(60);
    org.signature_method = SignatureMethod::RsaSha512;
    org.digest_method = DigestMethod::Sha1;
    s.save_provider(org.clone()).await.unwrap();
    let got = s.provider(ORG).await.unwrap().unwrap();
    assert_eq!(SamlProvider { id: got.id, ..org.clone() }, got);
    // Saving again updates the same row.
    s.save_provider(SamlProvider { issuer: Some("iss".into()), ..got.clone() }).await.unwrap();
    let again = s.provider(ORG).await.unwrap().unwrap();
    assert_eq!((again.id, again.issuer.as_deref()), (got.id, Some("iss")));

    let mut biz = SamlProvider::new(ProviderId(0), BIZ, "https://idp.example.com/biz", "CERT", 1_700_000_000);
    biz.provisioning_enabled = true;
    biz.scim_provisioning_state = ScimProvisioningState::Enabled;
    s.save_provider(biz.clone()).await.unwrap();
    let got_biz = s.provider(BIZ).await.unwrap().unwrap();
    assert_eq!(SamlProvider { id: got_biz.id, ..biz }, got_biz);

    // Identities with attributes, in order; long values survive through raw_value.
    let a = s.insert_identity(identity(ORG, 1, "alice")).await.unwrap();
    assert_eq!(a.guid.as_str().len(), 36);
    assert_eq!(a.scim, identity(ORG, 1, "alice").scim);
    let b = s.insert_identity(identity(ORG, 2, "bob")).await.unwrap();
    let c = s.insert_identity(identity(BIZ, 1, "carol")).await.unwrap();
    assert!(matches!(s.insert_identity(identity(ORG, 3, "ALICE")).await, Err(StorageError::Conflict { .. })));
    let all: Vec<IdentityId> = s.identities(ORG, IdentityQuery::All).await.unwrap().iter().map(|i| i.id).collect();
    assert_eq!(all, vec![a.id, b.id]);
    let q = |f| IdentityQuery::Filter(f);
    assert_eq!(s.identities(ORG, q(IdentityFilter::UserName("BOB@example.com".into()))).await.unwrap()[0].id, b.id);
    assert_eq!(s.identities(ORG, q(IdentityFilter::ExternalId("alice".into()))).await.unwrap()[0].id, a.id);
    assert_eq!(
        s.identities(ORG, q(IdentityFilter::Attribute { name: "emails".into(), value: "Bob@Example.com".into() }))
            .await
            .unwrap()[0]
            .id,
        b.id
    );
    assert_eq!(s.identities(ORG, IdentityQuery::User(UserId(2))).await.unwrap()[0].id, b.id);
    assert_eq!(s.identity_by_guid(ORG, &a.guid.0.to_uppercase()).await.unwrap().map(|i| i.id), Some(a.id));
    assert_eq!(s.identity_by_guid(BIZ, &a.guid.0).await.unwrap(), None);
    assert_eq!(s.identities_by_ids(&[c.id, a.id]).await.unwrap().iter().map(|i| i.id).collect::<Vec<_>>(), vec![c.id, a.id]);
    assert_eq!(s.identities_by_ids(&[c.id]).await.unwrap()[0].provider, BIZ);

    let mut a2 = a.clone();
    a2.deleted_at = Some(1_700_000_100);
    a2.scim.replace("userName", "renamed");
    s.update_identity(a2.clone()).await.unwrap();
    assert_eq!(s.identity_by_guid(ORG, &a.guid.0).await.unwrap().unwrap(), a2);

    // Sessions.
    let session = s
        .insert_session(ExternalIdentitySession {
            id: SessionId(0),
            user_session_id: UserSessionId(77),
            external_identity_id: b.id,
            expires_at: 1_700_003_600,
            created_at: 1_700_000_000,
        })
        .await
        .unwrap();
    assert_eq!(s.sessions(b.id).await.unwrap(), vec![session]);

    // Groups and members.
    let mut g = ExternalGroup::new(BIZ);
    g.external_id = "eng".into();
    g.display_name = "Engineering".into();
    g.members = vec![c.id];
    g.created_at = 1_700_000_000;
    g.updated_at = 1_700_000_000;
    let g = s.insert_group(g).await.unwrap();
    assert_eq!(g.members, vec![c.id]);
    let mut dup = ExternalGroup::new(BIZ);
    dup.external_id = "ENG".into();
    dup.display_name = "Other".into();
    assert!(matches!(s.insert_group(dup).await, Err(StorageError::Conflict { .. })));
    let d = s.insert_identity(identity(BIZ, 4, "dave")).await.unwrap();
    s.update_group(ExternalGroup { members: vec![d.id], display_name: "Eng".into(), ..g.clone() }).await.unwrap();
    let got_g = s.group_by_guid(BIZ, &g.guid.0).await.unwrap().unwrap();
    assert_eq!((got_g.members, got_g.display_name.as_str()), (vec![d.id], "Eng"));
    assert_eq!(s.groups(BIZ, Some(GroupFilter::DisplayName("eng".into()))).await.unwrap().len(), 1);
    assert!(s.groups(BIZ, Some(GroupFilter::Unsupported)).await.unwrap().is_empty());

    // Deleting an identity drops its sessions and memberships.
    s.delete_identity(d.id).await.unwrap();
    assert!(s.group_by_guid(BIZ, &g.guid.0).await.unwrap().unwrap().members.is_empty());
    s.delete_identity(b.id).await.unwrap();
    assert!(s.sessions(b.id).await.unwrap().is_empty());

    // Deleting a provider drops its identities and groups.
    assert!(s.delete_provider(BIZ).await.unwrap());
    assert!(!s.delete_provider(BIZ).await.unwrap());
    assert!(s.identities_by_ids(&[c.id]).await.unwrap().is_empty());
    assert_eq!(s.identities(ORG, IdentityQuery::All).await.unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs MySQL 8: set GITVAULT_TEST_MYSQL_URL and pass --ignored"]
async fn credential_authorizations_round_trip() {
    let s = store().await;
    let base = CredentialAuthorization {
        id: CredentialAuthorizationId(0),
        org: OrgId(10),
        credential: CredentialRef::OauthAccess(42),
        actor: UserId(1),
        is_application: false,
        token_last_eight: None,
        fingerprint_sha256: None,
        expires_at: None,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
        revoked_at: None,
        revoked_by: None,
    };
    let pat = s.insert_credential_authorization(base.clone()).await.unwrap();
    let jti = "0f8fad5b-d9cb-469f-a165-70867728950e";
    let stateless = s
        .insert_credential_authorization(CredentialAuthorization {
            credential: CredentialRef::Jti(jti.into()),
            token_last_eight: Some("abcd1234".into()),
            expires_at: Some(1_800_000_000),
            ..base.clone()
        })
        .await
        .unwrap();
    let key = s
        .insert_credential_authorization(CredentialAuthorization {
            org: OrgId(11),
            credential: CredentialRef::PublicKey(7),
            fingerprint_sha256: Some("SHA256:abc".into()),
            ..base.clone()
        })
        .await
        .unwrap();
    assert_eq!(s.credential_authorizations(OrgId(10)).await.unwrap(), vec![pat.clone(), stateless.clone()]);
    assert_eq!(s.authorizations_for_credential(&CredentialRef::Jti(jti.into())).await.unwrap(), vec![stateless.clone()]);
    assert_eq!(s.authorizations_for_credential(&CredentialRef::PublicKey(7)).await.unwrap(), vec![key.clone()]);
    let revoked = CredentialAuthorization { revoked_at: Some(1_700_000_500), revoked_by: Some(UserId(9)), ..pat.clone() };
    s.update_credential_authorization(revoked.clone()).await.unwrap();
    assert_eq!(s.credential_authorization(pat.id).await.unwrap(), Some(revoked));
    assert_eq!(s.delete_credential_authorizations(UserId(1), &[OrgId(10)]).await.unwrap(), 2);
    assert_eq!(s.credential_authorizations(OrgId(11)).await.unwrap(), vec![key]);
}
