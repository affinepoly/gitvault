/**
 * Deploy key helpers, from the legacy Rails views and models:
 * - `fingerprint`: PublicKey#fingerprint as shown in edit_repositories/_deploy_key.html.erb
 *   (`SHA256:` + unpadded base64 of the SHA-256 of the key blob). The REST payload has no
 *   fingerprint, so it is computed from `key`.
 * - `validateDeployKey`: the key types accepted by the new key form
 *   (forms/edit_repositories/deploy_keys/new_key_form/key_caption.html.erb).
 * - `lastAccessDescription`: application_helper.rb `last_access_description` ("Never used",
 *   "Last used within the last ...").
 */
import { sha256Digest } from './sha256';

export const KEY_TYPES = [
  'ssh-rsa',
  'ecdsa-sha2-nistp256',
  'ecdsa-sha2-nistp384',
  'ecdsa-sha2-nistp521',
  'ssh-ed25519',
  'sk-ecdsa-sha2-nistp256@openssh.com',
  'sk-ssh-ed25519@openssh.com',
] as const;

/** The base64 blob of an OpenSSH public key line (`type blob [comment]`), or null. */
export function keyBlob(key: string): string | null {
  const parts = key.trim().split(/\s+/);
  const blob = parts[1];
  if (!blob || !/^[A-Za-z0-9+/]+={0,2}$/.test(blob)) return null;
  return blob;
}

/** `SHA256:…` of the key, or null when the key cannot be read. Never throws (works on plain http). */
export async function fingerprint(key: string): Promise<string | null> {
  const blob = keyBlob(key);
  if (!blob) return null;
  try {
    const bytes = Uint8Array.from(atob(blob), (c) => c.charCodeAt(0));
    const digest = await sha256Digest(bytes);
    const b64 = btoa(String.fromCharCode(...digest)).replace(/=+$/, '');
    return `SHA256:${b64}`;
  } catch {
    return null;
  }
}

export interface DeployKeyErrors {
  title?: string;
  key?: string;
}

export function validateDeployKey(title: string, key: string): DeployKeyErrors {
  const errors: DeployKeyErrors = {};
  if (!title.trim()) errors.title = "Title can't be blank";
  const k = key.trim();
  if (!k) errors.key = "Key can't be blank";
  else {
    const type = k.split(/\s+/)[0] ?? '';
    if (!(KEY_TYPES as readonly string[]).includes(type)) errors.key = `Key is invalid. You must supply a key in OpenSSH public key format`;
    else if (!keyBlob(k)) errors.key = 'Key is invalid. You must supply a key in OpenSSH public key format';
  }
  return errors;
}

/** Rails `time_ago_in_words` buckets, as used by `last_accessed_at_time_ago_in_words`. */
export function lastAccessDescription(lastUsed: string | null | undefined, now = Date.now()): string {
  if (!lastUsed) return 'Never used';
  const days = (now - Date.parse(lastUsed)) / 86_400_000;
  if (days < 7) return 'Last used within the last week';
  if (days < 31) return `Last used within the last ${Math.ceil(days / 7)} weeks`;
  if (days < 365) return `Last used within the last ${Math.ceil(days / 30)} months`;
  return 'Last used more than a year ago';
}

/** `DeployKeysView#permissions_text`. */
export const permissionsText = (readOnly: boolean) => ` — ${readOnly ? 'Read-only' : 'Read/write'}`;
