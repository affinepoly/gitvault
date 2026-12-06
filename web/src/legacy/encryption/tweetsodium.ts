/**
 * Ported from /work/frontend/packages/encryption/tweetsodium.ts (libsodium `crypto_box_seal`).
 * Changes: the third-party `tweetnacl` and `blakejs` imports are replaced by ./nacl (same
 * primitives, no dependency); `seal` takes an optional ephemeral secret key for tests;
 * `sealOpen` added for tests and the dev mock server.
 */
import { BOX_NONCE_LENGTH, BOX_OVERHEAD_LENGTH, BOX_PUBLIC_KEY_LENGTH, blake2b, box, boxKeyPair, boxOpen, scalarMultBase } from './nacl';

// Authenticated sealing only prepends the nonce to the ciphertext. Anonymous
// sealing also prepends a random public key.
const overheadLength = BOX_OVERHEAD_LENGTH + BOX_PUBLIC_KEY_LENGTH;

/**
 * Generates a 24 byte nonce that is a blake2b digest of the ephemeral
 * public key and the recipient's public key.
 */
export function sealNonce(epk: Uint8Array, publicKey: Uint8Array): Uint8Array {
  return blake2b(BOX_NONCE_LENGTH, epk, publicKey);
}

/**
 * Encrypt a message for a recipient.
 *
 * @returns an array whose length is 48 bytes greater than the message's.
 */
export function seal(message: Uint8Array, publicKey: Uint8Array, ephemeralSecretKey?: Uint8Array): Uint8Array {
  const ekp = boxKeyPair(ephemeralSecretKey);

  const out = new Uint8Array(message.length + overheadLength);
  out.set(ekp.publicKey, 0);

  const nonce = sealNonce(ekp.publicKey, publicKey);

  const ct = box(message, nonce, publicKey, ekp.secretKey);
  out.set(ct, BOX_PUBLIC_KEY_LENGTH);

  return out;
}

/** `crypto_box_seal_open`; null when it does not verify. */
export function sealOpen(sealed: Uint8Array, secretKey: Uint8Array): Uint8Array | null {
  if (sealed.length < overheadLength) return null;
  const epk = sealed.subarray(0, BOX_PUBLIC_KEY_LENGTH);
  const nonce = sealNonce(epk, scalarMultBase(secretKey));
  return boxOpen(sealed.subarray(BOX_PUBLIC_KEY_LENGTH), nonce, epk, secretKey);
}
