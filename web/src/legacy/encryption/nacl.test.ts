import { test } from 'vitest';
import assert from 'node:assert/strict';
import { blake2b, scalarMult, scalarMultBase } from './nacl';
import { seal, sealOpen } from './tweetsodium';
import { encryptToBase64 } from './encrypt';
import { decode, encode } from './utils';

const hex = (b: Uint8Array) => Buffer.from(b).toString('hex');
const unhex = (s: string) => Uint8Array.from(Buffer.from(s, 'hex'));

test('BLAKE2b-512 of "abc" (RFC 7693 appendix A)', () => {
  assert.equal(
    hex(blake2b(64, new TextEncoder().encode('abc'))),
    'ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923',
  );
});

test('X25519 Diffie-Hellman (RFC 7748 section 6.1)', () => {
  const a = unhex('77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a');
  const b = unhex('5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb');
  assert.equal(hex(scalarMultBase(a)), '8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a');
  assert.equal(hex(scalarMultBase(b)), 'de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f');
  assert.equal(hex(scalarMult(a, scalarMultBase(b))), '4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742');
});

// Generated with tweetnacl 1.x (nacl.box) + blakejs, the libraries the legacy package used:
// recipient sk = 1..32, ephemeral sk = 200, 199, ..., message "super secret value".
test('crypto_box_seal matches the legacy tweetnacl/blakejs output', () => {
  const rsk = new Uint8Array(32).map((_, i) => i + 1);
  const esk = new Uint8Array(32).map((_, i) => 200 - i);
  assert.equal(encode(scalarMultBase(rsk)), 'B6N8vBQgk8i3VdwbEOhstCY3StFqqFPtC9/AsrhtHHw=');
  const sealed = seal(new TextEncoder().encode('super secret value'), scalarMultBase(rsk), esk);
  assert.equal(encode(sealed), 'ja/P7q6QRe6aeNeKmfzzLneB5EHrBzCWw0K44tzDthIJFknxf0ro9Z6IoAPIflAp4Ka9VPXy5fqLoU6M4Un9oirg');
});

test('sealed values open with the recipient key and fail when tampered', async () => {
  const rsk = crypto.getRandomValues(new Uint8Array(32));
  const pk = encode(scalarMultBase(rsk));
  for (const value of ['', 'x', 'a'.repeat(100), 'ünïcödé ✓']) {
    const sealed = decode(await encryptToBase64(value, pk));
    assert.equal(sealed.length, new TextEncoder().encode(value).length + 48);
    assert.equal(new TextDecoder().decode(sealOpen(sealed, rsk) ?? new Uint8Array([1])), value);
    sealed[sealed.length - 1] = (sealed[sealed.length - 1] ?? 0) ^ 1;
    assert.equal(sealOpen(sealed, rsk), null);
  }
});
