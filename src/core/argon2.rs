// SPDX-License-Identifier: GPL-3.0-only
//! BLAKE2b (RFC 7693) and Argon2id (RFC 9106, version 0x13), written from the RFCs as the Android
//! app does (Argon2.kt). Used only to open the encrypted exports of Proton Authenticator and
//! Stratum (Authenticator Pro). Checked in the tests against the RFC vectors and real files.

use crate::FormatError;

pub mod blake2b {
    const IV: [u64; 8] = [
        0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1,
        0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179,
    ];

    const SIGMA: [[usize; 16]; 10] = [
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

    /// BLAKE2b of [data] with an output of [out_len] bytes (1 to 64), no key.
    pub fn hash(data: &[u8], out_len: usize) -> Vec<u8> {
        assert!((1..=64).contains(&out_len));
        let mut h = IV;
        h[0] ^= 0x01010000 | out_len as u64;
        let mut m = [0u64; 16];
        let mut offset = 0;
        let mut counter: u128 = 0;
        while data.len() - offset > 128 {
            counter += 128;
            load(&data[offset..offset + 128], &mut m);
            compress(&mut h, &m, counter, false);
            offset += 128;
        }
        let rest = &data[offset..];
        counter += rest.len() as u128;
        load(rest, &mut m);
        compress(&mut h, &m, counter, true);
        let mut out = Vec::with_capacity(64);
        for w in h {
            out.extend_from_slice(&w.to_le_bytes());
        }
        out.truncate(out_len);
        out
    }

    fn load(data: &[u8], m: &mut [u64; 16]) {
        *m = [0; 16];
        for (i, &b) in data.iter().enumerate() {
            m[i / 8] |= (b as u64) << (8 * (i % 8));
        }
    }

    fn compress(h: &mut [u64; 8], m: &[u64; 16], counter: u128, last: bool) {
        let mut v = [0u64; 16];
        v[..8].copy_from_slice(h);
        v[8..].copy_from_slice(&IV);
        v[12] ^= counter as u64;
        v[13] ^= (counter >> 64) as u64;
        if last {
            v[14] = !v[14];
        }
        for r in 0..12 {
            let s = &SIGMA[r % 10];
            g(&mut v, 0, 4, 8, 12, m[s[0]], m[s[1]]);
            g(&mut v, 1, 5, 9, 13, m[s[2]], m[s[3]]);
            g(&mut v, 2, 6, 10, 14, m[s[4]], m[s[5]]);
            g(&mut v, 3, 7, 11, 15, m[s[6]], m[s[7]]);
            g(&mut v, 0, 5, 10, 15, m[s[8]], m[s[9]]);
            g(&mut v, 1, 6, 11, 12, m[s[10]], m[s[11]]);
            g(&mut v, 2, 7, 8, 13, m[s[12]], m[s[13]]);
            g(&mut v, 3, 4, 9, 14, m[s[14]], m[s[15]]);
        }
        for i in 0..8 {
            h[i] ^= v[i] ^ v[i + 8];
        }
    }

    fn g(v: &mut [u64; 16], a: usize, b: usize, c: usize, d: usize, x: u64, y: u64) {
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(x);
        v[d] = (v[d] ^ v[a]).rotate_right(32);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(24);
        v[a] = v[a].wrapping_add(v[b]).wrapping_add(y);
        v[d] = (v[d] ^ v[a]).rotate_right(16);
        v[c] = v[c].wrapping_add(v[d]);
        v[b] = (v[b] ^ v[c]).rotate_right(63);
    }
}

const VERSION: u32 = 0x13;
const TYPE_ID: u32 = 2;
/// 64-bit words in a 1 KiB block.
const WORDS: usize = 128;

/// The Argon2id tag of [password] and [salt]: [iterations] passes over [memory_kib] KiB in
/// [parallelism] lanes, [length] bytes out; [secret] and [ad] are RFC 9106's optional key and
/// associated data. Slow on purpose: call it off the main thread.
#[allow(clippy::too_many_arguments)]
pub fn argon2id(password: &[u8], salt: &[u8], iterations: u32, memory_kib: u32, parallelism: u32, length: usize, secret: &[u8], ad: &[u8]) -> Result<Vec<u8>, FormatError> {
    if iterations < 1 || parallelism < 1 || length < 4 || parallelism > 64 || iterations > 64 {
        return Err(FormatError::new("Unsupported Argon2 parameters"));
    }
    if memory_kib < 8 * parallelism || memory_kib > 1 << 20 {
        return Err(FormatError::new("Unsupported Argon2 memory size"));
    }
    let mut h0_input = Vec::new();
    let le32 = |v: &mut Vec<u8>, x: u32| v.extend_from_slice(&x.to_le_bytes());
    le32(&mut h0_input, parallelism);
    le32(&mut h0_input, length as u32);
    le32(&mut h0_input, memory_kib);
    le32(&mut h0_input, iterations);
    le32(&mut h0_input, VERSION);
    le32(&mut h0_input, TYPE_ID);
    le32(&mut h0_input, password.len() as u32);
    h0_input.extend_from_slice(password);
    le32(&mut h0_input, salt.len() as u32);
    h0_input.extend_from_slice(salt);
    le32(&mut h0_input, secret.len() as u32);
    h0_input.extend_from_slice(secret);
    le32(&mut h0_input, ad.len() as u32);
    h0_input.extend_from_slice(ad);
    let h0 = blake2b::hash(&h0_input, 64);
    crate::crypto::wipe(&mut h0_input);

    let p = parallelism as usize;
    let segment = memory_kib as usize / (4 * p);
    let lane_length = segment * 4;
    let blocks = lane_length * p;
    let mut mem = vec![0u64; blocks * WORDS];

    for lane in 0..p {
        for j in 0..2u32 {
            let mut seed = h0.clone();
            seed.extend_from_slice(&j.to_le_bytes());
            seed.extend_from_slice(&(lane as u32).to_le_bytes());
            let b = h_prime(&seed, 1024);
            let off = (lane * lane_length + j as usize) * WORDS;
            for k in 0..WORDS {
                mem[off + k] = u64::from_le_bytes(b[k * 8..k * 8 + 8].try_into().expect("8 bytes"));
            }
        }
    }

    let mut prev = [0u64; WORDS];
    let mut refb = [0u64; WORDS];
    let mut r = [0u64; WORDS];
    let mut tmp = [0u64; WORDS];
    let zero = [0u64; WORDS];
    let mut input = [0u64; WORDS];
    let mut address = [0u64; WORDS];

    for pass in 0..iterations as usize {
        for slice in 0..4usize {
            for lane in 0..p {
                let independent = pass == 0 && slice < 2;
                if independent {
                    input = [0; WORDS];
                    input[0] = pass as u64;
                    input[1] = lane as u64;
                    input[2] = slice as u64;
                    input[3] = blocks as u64;
                    input[4] = iterations as u64;
                    input[5] = TYPE_ID as u64;
                }
                let start = if pass == 0 && slice == 0 { 2 } else { 0 };
                if independent && start == 2 {
                    next_addresses(&mut input, &mut address, &zero, &mut r, &mut tmp);
                }
                let mut curr = lane * lane_length + slice * segment + start;
                for index in start..segment {
                    let prev_index = if curr.is_multiple_of(lane_length) { curr + lane_length - 1 } else { curr - 1 };
                    let pseudo: u64 = if independent {
                        if index % WORDS == 0 {
                            next_addresses(&mut input, &mut address, &zero, &mut r, &mut tmp);
                        }
                        address[index % WORDS]
                    } else {
                        mem[prev_index * WORDS]
                    };
                    let mut ref_lane = ((pseudo >> 32) % p as u64) as usize;
                    if pass == 0 && slice == 0 {
                        ref_lane = lane;
                    }
                    let same_lane = ref_lane == lane;
                    let area: i64 = if pass == 0 {
                        if same_lane { (slice * segment + index) as i64 - 1 } else { (slice * segment) as i64 + if index == 0 { -1 } else { 0 } }
                    } else if same_lane {
                        (lane_length - segment + index) as i64 - 1
                    } else {
                        (lane_length - segment) as i64 + if index == 0 { -1 } else { 0 }
                    };
                    let j1 = pseudo & 0xFFFF_FFFF;
                    let x = (j1 * j1) >> 32;
                    let y = ((area as u64).wrapping_mul(x)) >> 32;
                    let rel = area - 1 - y as i64;
                    let start_pos: i64 = if pass != 0 && slice != 3 { ((slice + 1) * segment) as i64 } else { 0 };
                    let ref_index = ((start_pos + rel).rem_euclid(lane_length as i64)) as usize;
                    let ref_block = ref_lane * lane_length + ref_index;

                    prev.copy_from_slice(&mem[prev_index * WORDS..(prev_index + 1) * WORDS]);
                    refb.copy_from_slice(&mem[ref_block * WORDS..(ref_block + 1) * WORDS]);
                    let with_xor = pass != 0;
                    let next = &mut mem[curr * WORDS..(curr + 1) * WORDS];
                    fill_block(&prev, &refb, next, with_xor, &mut r, &mut tmp);
                    curr += 1;
                }
            }
        }
    }

    let mut last = [0u64; WORDS];
    last.copy_from_slice(&mem[(lane_length - 1) * WORDS..lane_length * WORDS]);
    for lane in 1..p {
        let off = (lane * lane_length + lane_length - 1) * WORDS;
        for k in 0..WORDS {
            last[k] ^= mem[off + k];
        }
    }
    mem.iter_mut().for_each(|w| *w = 0);
    let mut out = Vec::with_capacity(1024);
    for w in last {
        out.extend_from_slice(&w.to_le_bytes());
    }
    Ok(h_prime(&out, length))
}

fn next_addresses(input: &mut [u64; WORDS], address: &mut [u64; WORDS], zero: &[u64; WORDS], r: &mut [u64; WORDS], tmp: &mut [u64; WORDS]) {
    input[6] = input[6].wrapping_add(1);
    let mut first = [0u64; WORDS];
    fill_block(zero, input, &mut first, false, r, tmp);
    fill_block(zero, &first, address, false, r, tmp);
}

/// next = G(prev, ref) (xor the old next too when [with_xor]).
fn fill_block(prev: &[u64; WORDS], refb: &[u64; WORDS], next: &mut [u64], with_xor: bool, r: &mut [u64; WORDS], tmp: &mut [u64; WORDS]) {
    for k in 0..WORDS {
        r[k] = prev[k] ^ refb[k];
        tmp[k] = if with_xor { r[k] ^ next[k] } else { r[k] };
    }
    for i in 0..8 {
        let o = 16 * i;
        round(r, [o, o + 1, o + 2, o + 3, o + 4, o + 5, o + 6, o + 7, o + 8, o + 9, o + 10, o + 11, o + 12, o + 13, o + 14, o + 15]);
    }
    for i in 0..8 {
        let o = 2 * i;
        round(r, [o, o + 1, o + 16, o + 17, o + 32, o + 33, o + 48, o + 49, o + 64, o + 65, o + 80, o + 81, o + 96, o + 97, o + 112, o + 113]);
    }
    for k in 0..WORDS {
        next[k] = tmp[k] ^ r[k];
    }
}

fn round(v: &mut [u64; WORDS], i: [usize; 16]) {
    gb(v, i[0], i[4], i[8], i[12]);
    gb(v, i[1], i[5], i[9], i[13]);
    gb(v, i[2], i[6], i[10], i[14]);
    gb(v, i[3], i[7], i[11], i[15]);
    gb(v, i[0], i[5], i[10], i[15]);
    gb(v, i[1], i[6], i[11], i[12]);
    gb(v, i[2], i[7], i[8], i[13]);
    gb(v, i[3], i[4], i[9], i[14]);
}

fn f_bla_mka(x: u64, y: u64) -> u64 {
    x.wrapping_add(y).wrapping_add(2u64.wrapping_mul((x & 0xFFFF_FFFF).wrapping_mul(y & 0xFFFF_FFFF)))
}

fn gb(v: &mut [u64; WORDS], a: usize, b: usize, c: usize, d: usize) {
    v[a] = f_bla_mka(v[a], v[b]);
    v[d] = (v[d] ^ v[a]).rotate_right(32);
    v[c] = f_bla_mka(v[c], v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(24);
    v[a] = f_bla_mka(v[a], v[b]);
    v[d] = (v[d] ^ v[a]).rotate_right(16);
    v[c] = f_bla_mka(v[c], v[d]);
    v[b] = (v[b] ^ v[c]).rotate_right(63);
}

/// The variable-length hash H' of RFC 9106.
fn h_prime(x: &[u8], len: usize) -> Vec<u8> {
    let mut input = (len as u32).to_le_bytes().to_vec();
    input.extend_from_slice(x);
    if len <= 64 {
        return blake2b::hash(&input, len);
    }
    let mut out = vec![0u8; len];
    let mut v = blake2b::hash(&input, 64);
    out[..32].copy_from_slice(&v[..32]);
    let mut pos = 32;
    while len - pos > 64 {
        v = blake2b::hash(&v, 64);
        out[pos..pos + 32].copy_from_slice(&v[..32]);
        pos += 32;
    }
    v = blake2b::hash(&v, len - pos);
    out[pos..].copy_from_slice(&v);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::hex;

    #[test]
    fn blake2b_and_argon2id_vectors() {
        // RFC 7693 appendix A: BLAKE2b-512("abc").
        assert_eq!(
            "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923",
            hex::encode(&blake2b::hash(b"abc", 64))
        );
        // RFC 9106 section 5.3: Argon2id, t=3, m=32 KiB, p=4, with secret and associated data.
        let tag = argon2id(&[1u8; 32], &[2u8; 16], 3, 32, 4, 32, &[3u8; 8], &[4u8; 12]).unwrap();
        assert_eq!("0d640df58d78766c08c037a34a8b53c9d01ef0452d75b65eb52520e96b01e659", hex::encode(&tag));
    }
}
