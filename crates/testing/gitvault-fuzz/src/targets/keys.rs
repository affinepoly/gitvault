//! Target 3: SSH public keys and `SSHSIG` signatures (`gitvault-keys`).
//!
//! GPG keys and signatures are not parsed here: `gitvault-keys` hands the
//! armored text to the gpgverify service (`gpgverify.rs`) and only reads its
//! decoded answer, so there is no local OpenPGP packet parser to fuzz.
//!
//! Properties:
//! - `ssh_key`: the API's path (`validate::prepare`, `parse_openssh`, the
//!   fingerprints, `bit_length`, `weak_key`) and `parse_rfc4253` never
//!   panic and finish in bounded time and memory; a parsed key re-encodes
//!   (`openssh`) to a key that parses to the same value.
//! - `sshsig`: `parse_blob`, `parse_pem`, `public_key` and `verify` never
//!   panic; a parsed signature armors back to the same value.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use gitvault_keys::ssh::sig::{armor, sign_ed25519, SshSignature};
use gitvault_keys::ssh::SshPublicKey;
use gitvault_keys::validate;
use gitvault_repo_admin::ssh_key;

use crate::Rng;

pub fn check_key(input: &[u8]) {
    let text = String::from_utf8_lossy(input);
    let (key, _title) = validate::prepare(Some(&text), None);
    let parsed = SshPublicKey::parse_openssh(&key);
    if let Ok(k) = &parsed {
        let again = SshPublicKey::parse_openssh(&k.openssh()).expect("a parsed key re-parses");
        assert_eq!(&again, k);
        assert_eq!(k.fingerprint_sha256().len(), 43);
        let _ = (k.fingerprint_md5(), k.bit_length());
    }
    let _ = validate::weak_key(&parsed);
    // The deploy-key copy of the parser (`gitvault-repo-admin`), with its
    // own weak-key check.
    let (deploy, _) = ssh_key::normalize(Some(&text), None);
    if let Ok(p) = ssh_key::parse_openssh(&deploy) {
        let _ = (p.fingerprint(), p.bit_length());
        if let Some(n) = &p.modulus {
            let _ = ssh_key::small_prime_factor(n);
        }
    }
    if let Ok(k) = SshPublicKey::parse_rfc4253(input) {
        assert_eq!(SshPublicKey::parse_rfc4253(&k.rfc4253()).as_ref(), Ok(&k));
        let _ = validate::weak_key(&Ok(k));
    }
}

pub fn check_sig(input: &[u8]) {
    if let Ok(sig) = SshSignature::parse_blob(input) {
        let _ = sig.public_key();
        let _ = sig.verify(b"tree 4b825dc642cb6eb9a060e54bf8d69288fbee4904\n");
        assert_eq!(SshSignature::parse_pem(&armor(&sig)).as_ref(), Ok(&sig));
    }
    let text = String::from_utf8_lossy(input);
    if let Ok(sig) = SshSignature::parse_pem(&text) {
        let _ = sig.public_key();
        let _ = sig.verify(b"message");
    }
}

// ---- generators ----

fn put_string(out: &mut Vec<u8>, s: &[u8]) {
    out.extend_from_slice(&(s.len() as u32).to_be_bytes());
    out.extend_from_slice(s);
}

/// A string whose length prefix may lie.
fn put_string_maybe_lying(rng: &mut Rng, out: &mut Vec<u8>, s: &[u8]) {
    if rng.one_in(40) {
        out.extend_from_slice(&(rng.interesting_u64() as u32).to_be_bytes());
        out.extend_from_slice(s);
    } else {
        put_string(out, s);
    }
}

const ALGOS: &[&str] = &[
    "ssh-rsa", "ssh-dss", "ecdsa-sha2-nistp256", "ecdsa-sha2-nistp384", "ecdsa-sha2-nistp521", "ssh-ed25519",
    "sk-ecdsa-sha2-nistp256@openssh.com", "sk-ssh-ed25519@openssh.com", "ssh-rsa-cert-v01@openssh.com",
    "ssh-ed25519-cert-v01@openssh.com", "ecdsa-sha2-nistp256-cert-v01@openssh.com",
    "sk-ssh-ed25519@openssh.com-cert-v01@openssh.com", "ssh-foo-cert-v01@openssh.com", "rsa-sha2-256", "ssh-xmss", "",
];

/// P-256 generator point, uncompressed.
const P256_G: &str = "046b17d1f2e12c4247f8bce6e563a440f277037d812deb33a0f4a13945d898c2964fe342e2fe1a7f9b8ee7eb4a7c0f9e162bce33576b315ececbb6406837bf51f5";

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn mpint(rng: &mut Rng, out: &mut Vec<u8>) {
    let bits = match rng.below(10) {
        0 => 0,
        1 => 8,
        2 => 1023,
        3 => 2047,
        4 => 2048,
        5 => 4096,
        6 => 8192,
        7 => 16384,
        // Over OpenSSH's 16384-bit cap, up to a megabyte.
        8 if rng.one_in(4) => *rng.pick(&[16392, 1 << 17, 1 << 20, 1 << 23]),
        _ => rng.below(64),
    };
    let mut b: Vec<u8> = (0..bits.div_ceil(8)).map(|_| rng.next_u64() as u8).collect();
    if let Some(first) = b.first_mut() {
        if rng.one_in(2) {
            *first |= 0x80; // negative unless a zero byte is prepended
            if rng.one_in(2) {
                b.insert(0, 0);
            }
        }
    }
    put_string_maybe_lying(rng, out, &b);
}

fn point(rng: &mut Rng) -> Vec<u8> {
    match rng.below(4) {
        0 => hex(P256_G),
        1 => {
            let mut p = hex(P256_G);
            p.truncate(33);
            p[0] = *rng.pick(&[2, 3]);
            p
        }
        _ => {
            let n = *rng.pick(&[32usize, 48, 66]);
            let mut p = vec![*rng.pick(&[4u8, 2, 3, 0])];
            p.extend((0..rng.pick(&[2 * n, n, n + 1]).to_owned()).map(|_| rng.next_u64() as u8));
            p
        }
    }
}

fn key_fields(rng: &mut Rng, base: &str, out: &mut Vec<u8>) {
    match base {
        "ssh-rsa" => {
            mpint(rng, out);
            mpint(rng, out);
        }
        "ssh-dss" => (0..4).for_each(|_| mpint(rng, out)),
        b if b.starts_with("ecdsa") || b.starts_with("sk-ecdsa") => {
            let curve = if rng.one_in(6) { *rng.pick(&["nistp384", "nistp521", "x"]) } else { "nistp256" };
            put_string_maybe_lying(rng, out, curve.as_bytes());
            let p = point(rng);
            put_string_maybe_lying(rng, out, &p);
            if b.starts_with("sk-") {
                put_string(out, b"ssh:");
            }
        }
        b => {
            let n = if rng.one_in(8) { rng.below(40) } else { 32 };
            let pk: Vec<u8> = (0..n).map(|_| rng.next_u64() as u8).collect();
            put_string_maybe_lying(rng, out, &pk);
            if b.starts_with("sk-") {
                put_string(out, b"ssh:");
            }
        }
    }
}

/// An RFC 4253 public key or certificate blob.
pub fn key_blob(rng: &mut Rng) -> Vec<u8> {
    let algo = *rng.pick(ALGOS);
    let mut out = Vec::new();
    put_string(&mut out, algo.as_bytes());
    if let Some(base) = algo.strip_suffix("-cert-v01@openssh.com") {
        put_string(&mut out, &rng.bytes(32)); // nonce
        key_fields(rng, base, &mut out);
        out.extend_from_slice(&rng.next_u64().to_be_bytes()); // serial
        out.extend_from_slice(&(rng.below(3) as u32).to_be_bytes());
        put_string(&mut out, b"id");
        put_string(&mut out, &rng.bytes(16));
        out.extend_from_slice(&rng.bytes(16).iter().copied().chain(std::iter::repeat(0)).take(16).collect::<Vec<u8>>());
        for _ in 0..rng.range(3, 6) {
            put_string(&mut out, &rng.bytes(8));
        }
    } else {
        key_fields(rng, algo, &mut out);
    }
    if rng.one_in(10) {
        out.extend_from_slice(&rng.bytes(8)); // trailing data
    }
    if rng.one_in(6) {
        rng.mutate(&mut out, 1 << 20);
    }
    out
}

pub fn generate_key(rng: &mut Rng) -> Vec<u8> {
    let blob = key_blob(rng);
    if rng.one_in(5) {
        return blob;
    }
    let algo = if rng.one_in(8) { *rng.pick(ALGOS) } else {
        // The algorithm the blob names, when it names one.
        let n = blob.get(..4).map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
        blob.get(4..4 + n).and_then(|a| std::str::from_utf8(a).ok()).unwrap_or("ssh-rsa")
    };
    let prefix = *rng.pick(&["", "", "SSH:", "SSHKey:", "  ", "\r\n"]);
    let comment = *rng.pick(&["", " user@host", " a b c", "\n", "\t\u{0}x"]);
    let mut b64 = STANDARD.encode(&blob);
    if rng.one_in(10) {
        b64.truncate(rng.below(b64.len() + 1));
    }
    let mut out = format!("{prefix}{algo} {b64}{comment}").into_bytes();
    if rng.one_in(10) {
        rng.mutate(&mut out, 1 << 21);
    }
    out
}

fn sig_blob(rng: &mut Rng, algo: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    put_string_maybe_lying(rng, &mut out, algo);
    let any = rng.below(600);
    let n = *rng.pick(&[0usize, 1, 64, 72, 256, 512, any]);
    let raw: Vec<u8> = (0..n).map(|_| rng.next_u64() as u8).collect();
    put_string_maybe_lying(rng, &mut out, &raw);
    if algo.starts_with(b"sk-") || rng.one_in(10) {
        out.push(rng.next_u64() as u8);
        out.extend_from_slice(&(rng.next_u64() as u32).to_be_bytes());
    }
    out
}

pub fn generate_sig(rng: &mut Rng) -> Vec<u8> {
    if rng.one_in(6) {
        // A genuine signature, sometimes damaged.
        let seed: [u8; 32] = std::array::from_fn(|_| rng.next_u64() as u8);
        let pair = ring::signature::Ed25519KeyPair::from_seed_unchecked(&seed).expect("seed");
        let mut pem = sign_ed25519(&pair, rng.pick(&["git", "file", ""]), b"message").into_bytes();
        if rng.one_in(2) {
            rng.mutate(&mut pem, 1 << 16);
        }
        return pem;
    }
    let mut out = b"SSHSIG".to_vec();
    let version = if rng.one_in(8) { rng.interesting_u64() as u32 } else { 1 };
    out.extend_from_slice(&version.to_be_bytes());
    let key = key_blob(rng);
    put_string_maybe_lying(rng, &mut out, &key);
    put_string(&mut out, rng.pick(&[&b"git"[..], b"file", b""]));
    put_string(&mut out, &rng.bytes(4));
    put_string(&mut out, rng.pick(&[&b"sha512"[..], b"sha256", b"sha1", b""]));
    let algo = *rng.pick(&[
        &b"ssh-ed25519"[..],
        b"rsa-sha2-256",
        b"rsa-sha2-512",
        b"ssh-rsa",
        b"ecdsa-sha2-nistp256",
        b"sk-ssh-ed25519@openssh.com",
        b"sk-ecdsa-sha2-nistp256@openssh.com",
        b"x",
    ]);
    let sig = sig_blob(rng, algo);
    put_string_maybe_lying(rng, &mut out, &sig);
    if rng.one_in(8) {
        rng.mutate(&mut out, 1 << 20);
    }
    if rng.one_in(3) {
        let wrapped = format!(
            "-----BEGIN SSH SIGNATURE-----\n{}\n-----END SSH SIGNATURE-----\n",
            STANDARD.encode(&out)
        );
        return wrapped.into_bytes();
    }
    out
}
