import { describe, expect, test } from 'vitest';
import { createHash } from 'node:crypto';
import { fingerprint, lastAccessDescription, validateDeployKey } from './deploy-key';
import { sha256 } from './sha256';

// Expected fingerprint from `ssh-keygen -lf` on this key.
const ED25519 = 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIC/RGOBHtDUiZWUbqchjFvEkL6umfTvTDrL/1/OHV1rD RSA test';

describe('deploy keys', () => {
  test('fingerprint is SHA256 of the key blob, unpadded base64', async () => {
    const fp = await fingerprint(ED25519);
    expect(fp).toBe('SHA256:B5AaCWiu11YrdRH036I8gqi2ZCLmic8DDvQI/lS2ar4');
    expect(await fingerprint('ssh-ed25519')).toBeNull();
    expect(await fingerprint('ssh-ed25519 not*base64')).toBeNull();
  });

  test('validation', () => {
    expect(validateDeployKey('', '')).toEqual({ title: "Title can't be blank", key: "Key can't be blank" });
    expect(validateDeployKey('ci', 'ssh-dss AAAA').key).toMatch(/OpenSSH public key format/);
    expect(validateDeployKey('ci', ED25519)).toEqual({});
  });

  test('last access', () => {
    const now = Date.parse('2026-12-06T00:00:00Z');
    expect(lastAccessDescription(null, now)).toBe('Never used');
    expect(lastAccessDescription('2026-12-04T00:00:00Z', now)).toBe('Last used within the last week');
    expect(lastAccessDescription('2026-11-20T00:00:00Z', now)).toBe('Last used within the last 3 weeks');
    expect(lastAccessDescription('2026-08-01T00:00:00Z', now)).toBe('Last used within the last 5 months');
  });
});

describe('sha256 without crypto.subtle (plain http)', () => {
  const hex = (b: Uint8Array) => Buffer.from(b).toString('hex');
  test('matches node:crypto on edge lengths', () => {
    for (const len of [0, 1, 3, 55, 56, 63, 64, 65, 119, 120, 1000]) {
      const data = Uint8Array.from({ length: len }, (_, i) => (i * 31 + 7) & 0xff);
      expect(hex(sha256(data))).toBe(createHash('sha256').update(data).digest('hex'));
    }
    expect(hex(sha256(new TextEncoder().encode('abc')))).toBe('ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad');
  });
  test('fingerprint falls back when crypto.subtle is undefined', async () => {
    const desc = Object.getOwnPropertyDescriptor(globalThis, 'crypto');
    Object.defineProperty(globalThis, 'crypto', { value: {}, configurable: true });
    try {
      expect(await fingerprint(ED25519)).toBe('SHA256:B5AaCWiu11YrdRH036I8gqi2ZCLmic8DDvQI/lS2ar4');
    } finally {
      if (desc) Object.defineProperty(globalThis, 'crypto', desc);
    }
  });
});
