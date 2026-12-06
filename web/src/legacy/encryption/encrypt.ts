/**
 * Ported from /work/frontend/packages/encryption/encrypt.ts, importing the local tweetsodium port.
 * `encryptToBase64` is the legacy `encryptString` from actions-secrets-variables-list/util.ts
 * (Buffer replaced by `encode`).
 */
import { seal } from './tweetsodium';
import { decode, encode } from './utils';

/**
 * Encrypt a message for a recipient.
 *
 * @param publicKey - Recipient's public key Uint8Array, or base64 string.
 * @param message - Message to encrypt.
 */
export async function encrypt(publicKey: Uint8Array | string, value: string): Promise<Uint8Array> {
  const encoder = new TextEncoder();

  if (typeof publicKey === 'string') {
    publicKey = decode(publicKey);
  }

  const messageBytes = encoder.encode(value);
  return seal(messageBytes, publicKey);
}

/** Sealed box of `value` for the base64 `publicKey`, base64 encoded (REST `encrypted_value`). */
export async function encryptToBase64(value: string, publicKey: string): Promise<string> {
  return encode(await encrypt(publicKey, value));
}
