use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair};

use super::*;
use crate::gpg::GpgKeyEmail;
use crate::gpgverify::GpgVerifyError;
use crate::memory::MemKeys;
use crate::ports::{AuthenticCommit, GpgKeyStore, SigningKeyStore};
use crate::signing_key::SigningKey;
use crate::ssh::sig::sign_ed25519;
use crate::ssh::{Algo, Material, SshPublicKey};

const PGP: &str = "-----BEGIN PGP SIGNATURE-----\nabc\n-----END PGP SIGNATURE-----";

fn opts() -> VerifyOptions {
    VerifyOptions { now: 1000, email_verification_enabled: true, persistent: true, save_to_db: true, ..VerifyOptions::default() }
}

fn req(id: &str, sig: Option<&str>, email: &str) -> SigningRequest {
    SigningRequest {
        id: id.into(),
        signature: sig.map(str::to_owned),
        message: Some(b"tree 1\n".to_vec()),
        email: Some(email.into()),
        network_id: Some(9),
        business: None,
    }
}

fn world() -> MemKeys {
    let w = MemKeys::new();
    w.users.add_user(1, "one");
    w.users.add_email(10, 1, "one@x.com", true);
    w.users.add_email(11, 1, "other@x.com", true);
    w
}

async fn add_gpg(w: &MemKeys, can_sign: bool, emails: Vec<GpgKeyEmail>) {
    let k = GpgKey {
        id: 0,
        user_id: 1,
        primary_key_id: None,
        name: None,
        key_id: vec![0xAB; 8],
        public_key: vec![1, 2, 3],
        raw_key: None,
        expires_at: Some(1),
        can_sign,
        can_encrypt_comms: false,
        can_encrypt_storage: false,
        can_certify: true,
        revoked: false,
        emails,
        created_at: 0,
        updated_at: 0,
    };
    w.gpg_keys.insert(k, vec![]).await.unwrap();
}

async fn run(w: &MemKeys, reqs: Vec<SigningRequest>) -> Vec<SigningResult> {
    verify_signatures(w, reqs, &opts()).await.unwrap()
}

#[tokio::test]
async fn screening_reasons() {
    let w = world();
    let r = run(&w, vec![
        req("a", None, "one@x.com"),
        req("b", Some("garbage"), "one@x.com"),
        req("c", Some(PGP), "nobody@x.com"),
    ])
    .await;
    let reasons: Vec<&str> = r.iter().map(|r| r.reason.as_str()).collect();
    assert_eq!(reasons, ["unsigned", "unknown_signature_type", "no_user"]);
    assert_eq!((r[0].verification().verified, r[0].verification().reason), (false, Reason::Unsigned));
}

#[tokio::test]
async fn gpg_paths() {
    let w = world();
    let emails = vec![GpgKeyEmail { email: "one@x.com".into(), user_email_id: Some(10) }];
    add_gpg(&w, true, emails).await;
    w.gpg.issuers.lock().unwrap().insert(PGP.into(), vec![0xAB; 8]);
    let other = PGP.replace("abc", "def");
    w.gpg.issuers.lock().unwrap().insert(other.clone(), vec![0xCD; 8]);

    // Invalid signature over the message.
    let r = run(&w, vec![req("a", Some(PGP), "one@x.com")]).await;
    assert_eq!(r[0].reason, Reason::Invalid);
    assert_eq!(r[0].key_id_hex().as_deref(), Some("ABABABABABABABAB"));

    // Valid (an expired key still verifies), and remembered.
    w.gpg.valid.lock().unwrap().push((PGP.into(), b"tree 1\n".to_vec()));
    let r = run(&w, vec![req("b", Some(PGP), "one@x.com")]).await;
    assert_eq!((r[0].valid, r[0].reason, r[0].verified_at), (true, Reason::Valid, Some(1000)));
    assert_eq!(r[0].signer, Some(1));
    let v = r[0].verification();
    assert!(v.verified && v.signature.as_deref() == Some(PGP) && v.payload.as_deref() == Some("tree 1\n"));
    assert_eq!(w.commits.rows.lock().unwrap().len(), 1);

    // Email not on the key; unknown key; malformed; service down.
    let r = run(&w, vec![
        req("c", Some(PGP), "other@x.com"),
        req("d", Some(&other), "one@x.com"),
        req("e", Some(&PGP.replace("abc", "zzz")), "one@x.com"),
    ])
    .await;
    let reasons: Vec<&str> = r.iter().map(|r| r.reason.as_str()).collect();
    assert_eq!(reasons, ["bad_email", "unknown_key", "malformed_signature"]);

    *w.gpg.fail.lock().unwrap() = Some(GpgVerifyError::Unavailable);
    let r = run(&w, vec![req("f", Some(PGP), "one@x.com")]).await;
    assert_eq!(r[0].reason, Reason::GpgverifyUnavailable);
    *w.gpg.fail.lock().unwrap() = Some(GpgVerifyError::BadResponse);
    let r = run(&w, vec![req("f", Some(PGP), "one@x.com")]).await;
    assert_eq!(r[0].reason, Reason::GpgverifyError);
    // A remembered commit is valid without the service (but still needs the key id).
    *w.gpg.fail.lock().unwrap() = None;
    let r = run(&w, vec![req("b", Some(PGP), "one@x.com")]).await;
    assert!(r[0].already_verified && r[0].valid);
}

#[tokio::test]
async fn gpg_not_signing_and_unverified_email() {
    let w = world();
    add_gpg(&w, false, vec![GpgKeyEmail { email: "one@x.com".into(), user_email_id: Some(10) }]).await;
    w.gpg.issuers.lock().unwrap().insert(PGP.into(), vec![0xAB; 8]);
    let r = run(&w, vec![req("a", Some(PGP), "one@x.com")]).await;
    assert_eq!(r[0].reason, Reason::NotSigningKey);

    w.users.accounts.lock().unwrap().get_mut(&1).unwrap().email_verified = false;
    let r = run(&w, vec![req("a", Some(PGP), "one@x.com")]).await;
    assert_eq!(r[0].reason, Reason::UnverifiedEmail);
}

#[tokio::test]
async fn ssh_paths() {
    let w = world();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
    let key = SshPublicKey { algo: Algo::Ed25519, material: Material::Ed25519 { pk: kp.public_key().as_ref().to_vec() } };
    let sig = sign_ed25519(&kp, "git", b"tree 1\n");

    let r = run(&w, vec![req("a", Some(&sig), "one@x.com")]).await;
    assert_eq!((r[0].kind, r[0].reason), (Some(SignatureKind::Ssh), Reason::UnknownKey));

    w.signing_keys
        .insert(SigningKey {
            id: 0,
            user_id: 1,
            title: None,
            key: key.openssh(),
            fingerprint_sha256: key.fingerprint_sha256(),
            created_at: 0,
            updated_at: 0,
        })
        .await
        .unwrap();
    let r = run(&w, vec![req("a", Some(&sig), "one@x.com")]).await;
    assert_eq!(r[0].reason, Reason::Valid);
    assert_eq!(r[0].ssh_fingerprint, Some(format!("SHA256:{}", key.fingerprint_sha256())));

    let mut bad = req("b", Some(&sig), "one@x.com");
    bad.message = Some(b"tree 2\n".to_vec());
    let wrong_ns = sign_ed25519(&kp, "file", b"tree 1\n");
    let r = run(&w, vec![bad, req("c", Some(&wrong_ns), "one@x.com")]).await;
    assert_eq!((r[0].reason, r[1].reason), (Reason::Invalid, Reason::MalformedSignature));
}

#[tokio::test]
async fn network_family_lookup() {
    let w = world();
    w.commits.families.lock().unwrap().insert(9, vec![9, 4]);
    w.commits.rows.lock().unwrap().push(AuthenticCommit {
        network_id: 4,
        oid: "x".into(),
        verified_at: Some(5),
        push_id: None,
        pusher_id: None,
        pushed_at: None,
    });
    w.gpg.issuers.lock().unwrap().insert(PGP.into(), vec![0xAB; 8]);
    let r = run(&w, vec![req("x", Some(PGP), "one@x.com")]).await;
    assert_eq!((r[0].valid, r[0].reason, r[0].verified_at), (true, Reason::Valid, Some(5)));
    assert!(w.gpg_keys.all().is_empty());
}
