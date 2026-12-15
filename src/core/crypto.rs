// SPDX-License-Identifier: GPL-3.0-only
//! The cryptography the vault and the importers use: AES-256-GCM, AES-256-CBC, PBKDF2, scrypt and
//! hashes, on the RustCrypto crates; random bytes from the kernel.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use hmac::Mac;
use sha2::Digest;
use zeroize::Zeroize;

use crate::FormatError;

/// [N] random bytes from the kernel.
pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the kernel's random numbers");
    b
}

pub fn random_vec(n: usize) -> Vec<u8> {
    let mut b = vec![0u8; n];
    getrandom::fill(&mut b).expect("the kernel's random numbers");
    b
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    sha2::Sha256::digest(data).into()
}

/// The hash a PBKDF2 uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Prf {
    Sha1,
    Sha256,
    Sha512,
}

/// PBKDF2 (RFC 8018). An empty password counts as wrong, as on Android (javax.crypto refuses it).
pub fn pbkdf2(prf: Prf, password: &[u8], salt: &[u8], iterations: u32, length: usize) -> Vec<u8> {
    let mut out = vec![0u8; length];
    match prf {
        Prf::Sha1 => pbkdf2::pbkdf2::<hmac::SimpleHmac<sha1::Sha1>>(password, salt, iterations, &mut out),
        Prf::Sha256 => pbkdf2::pbkdf2::<hmac::SimpleHmac<sha2::Sha256>>(password, salt, iterations, &mut out),
        Prf::Sha512 => pbkdf2::pbkdf2::<hmac::SimpleHmac<sha2::Sha512>>(password, salt, iterations, &mut out),
    }
    .expect("any key length works for HMAC");
    out
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut m = <hmac::SimpleHmac<sha2::Sha256> as hmac::KeyInit>::new_from_slice(key).expect("any key length");
    m.update(data);
    m.finalize().into_bytes().into()
}

/// Biggest scrypt working memory accepted (bytes), so a hostile file can't ask for gigabytes.
pub const SCRYPT_MAX_MEMORY: u64 = 256 * 1024 * 1024;

/// scrypt (RFC 7914) with the checks the Android app makes: n a power of two above 1, r and p
/// from 1 to 64, at most 256 MiB.
pub fn scrypt(password: &[u8], salt: &[u8], n: u32, r: u32, p: u32, length: usize) -> Result<Vec<u8>, FormatError> {
    if n <= 1 || !n.is_power_of_two() {
        return Err(FormatError::new("n must be a power of two above 1"));
    }
    if !(1..=64).contains(&r) || !(1..=64).contains(&p) {
        return Err(FormatError::new("Unsupported r or p"));
    }
    if n as u64 * r as u64 * 128 > SCRYPT_MAX_MEMORY {
        return Err(FormatError::new("These scrypt parameters need too much memory"));
    }
    if !(1..=1024).contains(&length) {
        return Err(FormatError::new("Unsupported length"));
    }
    let params = scrypt::Params::new(n.trailing_zeros() as u8, r, p).map_err(|_| FormatError::new("Unsupported scrypt parameters"))?;
    let mut out = vec![0u8; length];
    scrypt::scrypt(password, salt, &params, &mut out).map_err(|_| FormatError::new("scrypt failed"))?;
    Ok(out)
}

/// AES-256-GCM sealing with a fresh random 96-bit nonce: (ciphertext without tag, nonce, tag).
pub fn gcm_seal(key: &[u8], plain: &[u8]) -> (Vec<u8>, [u8; 12], [u8; 16]) {
    let nonce = random::<12>();
    let c = aes_gcm::Aes256Gcm::new_from_slice(key).expect("a 32-byte key");
    let mut out = c.encrypt(&nonce.into(), plain).expect("AES-GCM encryption");
    let tag: [u8; 16] = out[out.len() - 16..].try_into().expect("16-byte tag");
    out.truncate(out.len() - 16);
    (out, nonce, tag)
}

/// Opens ciphertext + tag (separate) with [nonce]; None when the key is wrong or the data changed.
pub fn gcm_open_parts(key: &[u8], data: &[u8], nonce: &[u8], tag: &[u8]) -> Option<Vec<u8>> {
    let mut all = Vec::with_capacity(data.len() + tag.len());
    all.extend_from_slice(data);
    all.extend_from_slice(tag);
    gcm_open(key, nonce, &all, &[])
}

/// Opens ciphertext-with-tag; [aad] is the additional authenticated data (may be empty).
pub fn gcm_open(key: &[u8], nonce: &[u8], data_and_tag: &[u8], aad: &[u8]) -> Option<Vec<u8>> {
    if key.len() != 32 || nonce.len() != 12 || data_and_tag.len() < 16 {
        return None;
    }
    let c = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    let n: [u8; 12] = nonce.try_into().ok()?;
    c.decrypt(&n.into(), Payload { msg: data_and_tag, aad }).ok()
}

/// AES-256-CBC with PKCS#7 padding (Stratum's legacy backups); None when the padding is wrong.
pub fn cbc_open(key: &[u8], iv: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    use cbc::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};
    if key.len() != 32 || iv.len() != 16 || data.is_empty() || !data.len().is_multiple_of(16) {
        return None;
    }
    let d = cbc::Decryptor::<aes::Aes256>::new_from_slices(key, iv).ok()?;
    d.decrypt_padded_vec::<Pkcs7>(data).ok()
}

/// Wipes a buffer of key material.
pub fn wipe(b: &mut [u8]) {
    b.zeroize();
}

#[cfg(test)]
mod tests {
    //! CryptoTest.kt
    use super::*;
    use crate::codec::hex;

    /// RFC 7914 section 12 (the 2^20 vector needs 1 GiB and is left out).
    #[test]
    fn scrypt_rfc7914() {
        assert_eq!(
            "77d6576238657b203b19ca42c18a0497f16b4844e3074ae8dfdffa3fede21442fcd0069ded0948f8326a753a0fc81f17e8d3e0fb2e0d3628cf35e20c38d18906",
            hex::encode(&scrypt(b"", b"", 16, 1, 1, 64).unwrap())
        );
        assert_eq!(
            "fdbabe1c9d3472007856e7190d01e9fe7c6ad7cbc8237830e77376634b3731622eaf30d92e22a3886ff109279d9830dac727afb94a83ee6d8360cbdfa2cc0640",
            hex::encode(&scrypt(b"password", b"NaCl", 1024, 8, 16, 64).unwrap())
        );
        assert_eq!(
            "7023bdcb3afd7348461c06cd81fd38ebfda8fbba904f8e3ea9b543f6545da1f2d5432955613f0fcf62d49705242a9af9e61e85dc0d651e40dfcf017b45575887",
            hex::encode(&scrypt(b"pleaseletmein", b"SodiumChloride", 16384, 8, 1, 64).unwrap())
        );
        assert!(scrypt(b"x", b"y", 1 << 22, 8, 1, 32).is_err());
        assert!(scrypt(b"x", b"y", 1000, 8, 1, 32).is_err());
    }

    /// RFC 7914 section 11 (PBKDF2-HMAC-SHA256).
    #[test]
    fn pbkdf2_rfc7914() {
        assert_eq!(
            "55ac046e56e3089fec1691c22544b605f94185216dde0465e68b9d57c20dacbc49ca9cccf179b645991664b39d77ef317c71b845b1e30bd509112041d3a19783",
            hex::encode(&pbkdf2(Prf::Sha256, b"passwd", b"salt", 1, 64))
        );
        assert_eq!(
            "4ddcd8f60b98be21830cee5ef22701f9641a4418d04c0414aeff08876b34ab56a1d425a1225833549adb841b51c9b3176a272bdebba1d078478f62b397f33c8d",
            hex::encode(&pbkdf2(Prf::Sha256, b"Password", b"NaCl", 80000, 64))
        );
    }

    /// RFC 6070 (PBKDF2-HMAC-SHA1, used by andOTP).
    #[test]
    fn pbkdf2_sha1_rfc6070() {
        assert_eq!("0c60c80f961f0e71f3a9b524af6012062fe037a6", hex::encode(&pbkdf2(Prf::Sha1, b"password", b"salt", 1, 20)));
        assert_eq!("4b007901b765489abead49d926f721d065a429c1", hex::encode(&pbkdf2(Prf::Sha1, b"password", b"salt", 4096, 20)));
        assert_eq!("3d2eec4fe41c849b80c8d83662c0e44a8b291a964cf2f07038", hex::encode(&pbkdf2(Prf::Sha1, b"passwordPASSWORDpassword", b"saltSALTsaltSALTsaltSALTsaltSALTsalt", 4096, 25)));
    }

    /// RFC 4231 test case 2 (HMAC-SHA256 with a short key).
    #[test]
    fn hmac_sha256_rfc4231() {
        assert_eq!("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843", hex::encode(&hmac_sha256(b"Jefe", b"what do ya want for nothing?")));
    }

    #[test]
    fn gcm_seal_and_open() {
        let key = random::<32>();
        let plain = b"secret codes";
        let (mut ct, nonce, tag) = gcm_seal(&key, plain);
        assert_eq!(plain.to_vec(), gcm_open_parts(&key, &ct, &nonce, &tag).unwrap());
        assert!(gcm_open_parts(&random::<32>(), &ct, &nonce, &tag).is_none());
        ct[0] ^= 1;
        assert!(gcm_open_parts(&key, &ct, &nonce, &tag).is_none());
    }
}
