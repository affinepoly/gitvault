/**
 * The subset of NaCl that `crypto_box_seal` needs, standing in for the third-party `tweetnacl` and
 * `blakejs` packages the legacy `packages/encryption` imported (no crypto dependency here):
 *
 * - X25519 (`crypto_scalarmult`, RFC 7748 Montgomery ladder)
 * - HSalsa20 / XSalsa20 (`crypto_core_hsalsa20`, `crypto_stream_xor`), structured as in TweetNaCl
 * - Poly1305 (`crypto_onetimeauth`, RFC 8439 arithmetic)
 * - `crypto_box` = HSalsa20(X25519(sk, pk)) key + `crypto_secretbox` (XSalsa20-Poly1305)
 * - BLAKE2b with variable output length (RFC 7693), for the sealed-box nonce
 *
 * Field and Poly1305 arithmetic use BigInt: simple and checkable, not constant-time. That is
 * acceptable here because the only secret is a fresh ephemeral key used once in the browser of the
 * user who typed the value. Outputs are checked against TweetNaCl, libsodium and RFC vectors in
 * nacl.test.ts.
 */

// ---------------------------------------------------------------- helpers

const le = (b: Uint8Array): bigint => {
  let n = 0n;
  for (let i = b.length - 1; i >= 0; i--) n = (n << 8n) | BigInt(b[i] ?? 0);
  return n;
};

const toLe = (n: bigint, len: number): Uint8Array => {
  const out = new Uint8Array(len);
  for (let i = 0; i < len; i++) {
    out[i] = Number(n & 0xffn);
    n >>= 8n;
  }
  return out;
};

const ld32 = (x: Uint8Array, i: number): number => ((x[i] ?? 0) | ((x[i + 1] ?? 0) << 8) | ((x[i + 2] ?? 0) << 16) | ((x[i + 3] ?? 0) << 24)) >>> 0;

const st32 = (x: Uint8Array, j: number, u: number): void => {
  for (let i = 0; i < 4; i++) {
    x[j + i] = u & 255;
    u >>>= 8;
  }
};

const L32 = (x: number, c: number): number => ((x << c) | (x >>> (32 - c))) >>> 0;

// ---------------------------------------------------------------- X25519

const P = (1n << 255n) - 19n;
const A24 = 121665n;
const mod = (a: bigint): bigint => {
  const r = a % P;
  return r < 0n ? r + P : r;
};

function modPow(b: bigint, e: bigint): bigint {
  let r = 1n;
  b = mod(b);
  while (e > 0n) {
    if (e & 1n) r = (r * b) % P;
    b = (b * b) % P;
    e >>= 1n;
  }
  return r;
}

/** X25519(k, u) per RFC 7748 section 5. */
export function scalarMult(k: Uint8Array, u: Uint8Array): Uint8Array {
  const e = Uint8Array.from(k);
  e[0] = (e[0] ?? 0) & 248;
  e[31] = ((e[31] ?? 0) & 127) | 64;
  const kk = le(e);
  const uu = Uint8Array.from(u);
  uu[31] = (uu[31] ?? 0) & 127;
  const x1 = mod(le(uu));
  let x2 = 1n;
  let z2 = 0n;
  let x3 = x1;
  let z3 = 1n;
  let swap = 0n;
  for (let t = 254n; t >= 0n; t--) {
    const kt = (kk >> t) & 1n;
    swap ^= kt;
    if (swap) {
      [x2, x3] = [x3, x2];
      [z2, z3] = [z3, z2];
    }
    swap = kt;
    const A = mod(x2 + z2);
    const AA = (A * A) % P;
    const B = mod(x2 - z2);
    const BB = (B * B) % P;
    const E = mod(AA - BB);
    const C = mod(x3 + z3);
    const D = mod(x3 - z3);
    const DA = (D * A) % P;
    const CB = (C * B) % P;
    x3 = mod((DA + CB) * (DA + CB));
    z3 = mod(x1 * mod((DA - CB) * (DA - CB)));
    x2 = (AA * BB) % P;
    z2 = mod(E * (AA + A24 * E));
  }
  if (swap) {
    [x2, x3] = [x3, x2];
    [z2, z3] = [z3, z2];
  }
  return toLe(mod(x2 * modPow(z2, P - 2n)), 32);
}

const BASE = new Uint8Array(32);
BASE[0] = 9;

export const scalarMultBase = (k: Uint8Array): Uint8Array => scalarMult(k, BASE);

// ---------------------------------------------------------------- Salsa20 core (TweetNaCl `core`)

const SIGMA = new Uint8Array([101, 120, 112, 97, 110, 100, 32, 51, 50, 45, 98, 121, 116, 101, 32, 107]); // "expand 32-byte k"

function core(out: Uint8Array, inp: Uint8Array, k: Uint8Array, c: Uint8Array, h: boolean): void {
  const w = new Uint32Array(16);
  const x = new Uint32Array(16);
  const y = new Uint32Array(16);
  const t = new Uint32Array(4);
  for (let i = 0; i < 4; i++) {
    x[5 * i] = ld32(c, 4 * i);
    x[1 + i] = ld32(k, 4 * i);
    x[6 + i] = ld32(inp, 4 * i);
    x[11 + i] = ld32(k, 16 + 4 * i);
  }
  for (let i = 0; i < 16; i++) y[i] = x[i] ?? 0;
  for (let i = 0; i < 20; i++) {
    for (let j = 0; j < 4; j++) {
      for (let m = 0; m < 4; m++) t[m] = x[(5 * j + 4 * m) % 16] ?? 0;
      t[1] = (t[1] ?? 0) ^ L32(((t[0] ?? 0) + (t[3] ?? 0)) >>> 0, 7);
      t[2] = (t[2] ?? 0) ^ L32(((t[1] ?? 0) + (t[0] ?? 0)) >>> 0, 9);
      t[3] = (t[3] ?? 0) ^ L32(((t[2] ?? 0) + (t[1] ?? 0)) >>> 0, 13);
      t[0] = (t[0] ?? 0) ^ L32(((t[3] ?? 0) + (t[2] ?? 0)) >>> 0, 18);
      for (let m = 0; m < 4; m++) w[4 * j + ((j + m) % 4)] = t[m] ?? 0;
    }
    for (let m = 0; m < 16; m++) x[m] = w[m] ?? 0;
  }
  if (h) {
    for (let i = 0; i < 16; i++) x[i] = ((x[i] ?? 0) + (y[i] ?? 0)) >>> 0;
    for (let i = 0; i < 4; i++) {
      x[5 * i] = ((x[5 * i] ?? 0) - ld32(c, 4 * i)) >>> 0;
      x[6 + i] = ((x[6 + i] ?? 0) - ld32(inp, 4 * i)) >>> 0;
    }
    for (let i = 0; i < 4; i++) {
      st32(out, 4 * i, x[5 * i] ?? 0);
      st32(out, 16 + 4 * i, x[6 + i] ?? 0);
    }
  } else {
    for (let i = 0; i < 16; i++) st32(out, 4 * i, ((x[i] ?? 0) + (y[i] ?? 0)) >>> 0);
  }
}

/** HSalsa20(k, n16): derives a 32-byte subkey. */
export function hsalsa20(n16: Uint8Array, k: Uint8Array): Uint8Array {
  const out = new Uint8Array(32);
  core(out, n16, k, SIGMA, true);
  return out;
}

/** Salsa20 stream with an 8-byte nonce, XORed into `m` (TweetNaCl `crypto_stream_salsa20_xor`). */
function salsa20Xor(m: Uint8Array, n8: Uint8Array, k: Uint8Array): Uint8Array {
  const c = new Uint8Array(m.length);
  const z = new Uint8Array(16);
  const x = new Uint8Array(64);
  z.set(n8.subarray(0, 8));
  let pos = 0;
  let b = m.length;
  while (b > 0) {
    core(x, z, k, SIGMA, false);
    const n = Math.min(64, b);
    for (let i = 0; i < n; i++) c[pos + i] = (m[pos + i] ?? 0) ^ (x[i] ?? 0);
    let u = 1;
    for (let i = 8; i < 16; i++) {
      u = (u + (z[i] ?? 0)) | 0;
      z[i] = u & 0xff;
      u >>>= 8;
    }
    b -= n;
    pos += n;
  }
  return c;
}

/** XSalsa20 stream XOR with a 24-byte nonce (`crypto_stream_xor`). */
export const xsalsa20Xor = (m: Uint8Array, n24: Uint8Array, k: Uint8Array): Uint8Array => salsa20Xor(m, n24.subarray(16), hsalsa20(n24.subarray(0, 16), k));

// ---------------------------------------------------------------- Poly1305

const P1305 = (1n << 130n) - 5n;

export function poly1305(m: Uint8Array, key: Uint8Array): Uint8Array {
  const r = le(key.subarray(0, 16)) & 0x0ffffffc0ffffffc0ffffffc0fffffffn;
  const s = le(key.subarray(16, 32));
  let acc = 0n;
  for (let i = 0; i < m.length; i += 16) {
    const block = m.subarray(i, Math.min(i + 16, m.length));
    const n = le(block) + (1n << BigInt(8 * block.length));
    acc = ((acc + n) * r) % P1305;
  }
  return toLe((acc + s) & ((1n << 128n) - 1n), 16);
}

// ---------------------------------------------------------------- secretbox / box

/** `crypto_secretbox_easy`: 16-byte tag followed by the ciphertext. */
export function secretbox(m: Uint8Array, n24: Uint8Array, k: Uint8Array): Uint8Array {
  const padded = new Uint8Array(32 + m.length);
  padded.set(m, 32);
  const c = xsalsa20Xor(padded, n24, k);
  const tag = poly1305(c.subarray(32), c.subarray(0, 32));
  const out = new Uint8Array(16 + m.length);
  out.set(tag, 0);
  out.set(c.subarray(32), 16);
  return out;
}

/** `crypto_secretbox_open_easy`; null when the tag does not verify. */
export function secretboxOpen(box: Uint8Array, n24: Uint8Array, k: Uint8Array): Uint8Array | null {
  if (box.length < 16) return null;
  const padded = new Uint8Array(32 + box.length - 16);
  padded.set(box.subarray(16), 32);
  const stream = xsalsa20Xor(new Uint8Array(32), n24, k);
  const tag = poly1305(box.subarray(16), stream);
  let d = 0;
  for (let i = 0; i < 16; i++) d |= (tag[i] ?? 0) ^ (box[i] ?? 0);
  if (d !== 0) return null;
  return xsalsa20Xor(padded, n24, k).subarray(32);
}

/** `crypto_box_beforenm`: HSalsa20 of the X25519 shared secret with a zero nonce. */
export const boxBeforeNm = (pk: Uint8Array, sk: Uint8Array): Uint8Array => hsalsa20(new Uint8Array(16), scalarMult(sk, pk));

/** `crypto_box_easy` (tweetnacl `nacl.box`). */
export const box = (m: Uint8Array, n24: Uint8Array, pk: Uint8Array, sk: Uint8Array): Uint8Array => secretbox(m, n24, boxBeforeNm(pk, sk));

export const boxOpen = (c: Uint8Array, n24: Uint8Array, pk: Uint8Array, sk: Uint8Array): Uint8Array | null => secretboxOpen(c, n24, boxBeforeNm(pk, sk));

export function boxKeyPair(secretKey?: Uint8Array): { publicKey: Uint8Array; secretKey: Uint8Array } {
  const sk = secretKey ?? crypto.getRandomValues(new Uint8Array(32));
  return { publicKey: scalarMultBase(sk), secretKey: sk };
}

export const BOX_PUBLIC_KEY_LENGTH = 32;
export const BOX_NONCE_LENGTH = 24;
export const BOX_OVERHEAD_LENGTH = 16;

// ---------------------------------------------------------------- BLAKE2b (RFC 7693)

const M64 = (1n << 64n) - 1n;
const IV = [
  0x6a09e667f3bcc908n, 0xbb67ae8584caa73bn, 0x3c6ef372fe94f82bn, 0xa54ff53a5f1d36f1n,
  0x510e527fade682d1n, 0x9b05688c2b3e6c1fn, 0x1f83d9abfb41bd6bn, 0x5be0cd19137e2179n,
];
const SIGMA2 = [
  [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
  [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
  [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
  [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
  [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
  [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
  [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
  [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
  [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
  [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
];
const rotr = (x: bigint, n: bigint): bigint => ((x >> n) | (x << (64n - n))) & M64;

function compress(h: bigint[], block: Uint8Array, t: bigint, last: boolean): void {
  const m: bigint[] = [];
  for (let i = 0; i < 16; i++) m.push(le(block.subarray(i * 8, i * 8 + 8)));
  const v = [...h, ...IV];
  v[12] = (v[12] ?? 0n) ^ (t & M64);
  v[13] = (v[13] ?? 0n) ^ (t >> 64n);
  if (last) v[14] = (v[14] ?? 0n) ^ M64;
  const G = (a: number, b: number, c: number, d: number, x: bigint, y: bigint) => {
    v[a] = ((v[a] ?? 0n) + (v[b] ?? 0n) + x) & M64;
    v[d] = rotr((v[d] ?? 0n) ^ (v[a] ?? 0n), 32n);
    v[c] = ((v[c] ?? 0n) + (v[d] ?? 0n)) & M64;
    v[b] = rotr((v[b] ?? 0n) ^ (v[c] ?? 0n), 24n);
    v[a] = ((v[a] ?? 0n) + (v[b] ?? 0n) + y) & M64;
    v[d] = rotr((v[d] ?? 0n) ^ (v[a] ?? 0n), 16n);
    v[c] = ((v[c] ?? 0n) + (v[d] ?? 0n)) & M64;
    v[b] = rotr((v[b] ?? 0n) ^ (v[c] ?? 0n), 63n);
  };
  for (let r = 0; r < 12; r++) {
    const s = SIGMA2[r % 10] ?? [];
    const mm = (i: number) => m[s[i] ?? 0] ?? 0n;
    G(0, 4, 8, 12, mm(0), mm(1));
    G(1, 5, 9, 13, mm(2), mm(3));
    G(2, 6, 10, 14, mm(4), mm(5));
    G(3, 7, 11, 15, mm(6), mm(7));
    G(0, 5, 10, 15, mm(8), mm(9));
    G(1, 6, 11, 12, mm(10), mm(11));
    G(2, 7, 8, 13, mm(12), mm(13));
    G(3, 4, 9, 14, mm(14), mm(15));
  }
  for (let i = 0; i < 8; i++) h[i] = (h[i] ?? 0n) ^ (v[i] ?? 0n) ^ (v[i + 8] ?? 0n);
}

/** Unkeyed BLAKE2b of the concatenated inputs, `outLen` bytes (1..64). */
export function blake2b(outLen: number, ...inputs: Uint8Array[]): Uint8Array {
  const total = inputs.reduce((n, a) => n + a.length, 0);
  const data = new Uint8Array(total);
  let off = 0;
  for (const a of inputs) {
    data.set(a, off);
    off += a.length;
  }
  const h = [...IV];
  h[0] = (h[0] ?? 0n) ^ 0x01010000n ^ BigInt(outLen);
  const blocks = Math.max(1, Math.ceil(data.length / 128));
  for (let i = 0; i < blocks; i++) {
    const last = i === blocks - 1;
    const block = new Uint8Array(128);
    block.set(data.subarray(i * 128, Math.min((i + 1) * 128, data.length)));
    const t = last ? BigInt(data.length) : BigInt((i + 1) * 128);
    compress(h, block, t, last);
  }
  const out = new Uint8Array(64);
  h.forEach((w, i) => out.set(toLe(w, 8), i * 8));
  return out.subarray(0, outLen);
}
