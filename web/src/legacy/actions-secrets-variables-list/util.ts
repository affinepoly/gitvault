/**
 * Ported from /work/frontend/packages/actions-secrets-variables-list/util.ts.
 * Changes: `encryptString` uses the local port of packages/encryption (no Buffer).
 */
import { encryptToBase64 } from '../encryption/encrypt';

/**
 * Capitalizes the first Unicode codepoint of a string and lowercases the rest.
 */
export function capitalize(s: string): string {
  const first = [...s][0];
  if (!first) return s;
  return first.toUpperCase() + s.slice(first.length).toLowerCase();
}

export async function encryptString(itemValue: string, publicKey: string) {
  return encryptToBase64(itemValue, publicKey);
}
