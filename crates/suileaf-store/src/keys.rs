//! Binary envelopes shared by all hosts. Callers supply an unambiguous AAD
//! identifying the vault, purpose and record, with the revision for content.
//! SLE1 | nonce | ciphertext | tag
//! SLP1 | salt  | nonce | encrypted 32-byte key | tag
//! A format version fixes the algorithms and work factor. Never take KDF
//! parameters from a remote object or silently change the v1 parameters.

use anyhow::{Context, Result, anyhow, ensure};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, aead::AeadInPlace};
use rand_core::{OsRng, RngCore};
use zeroize::Zeroizing;

const DATA: &[u8; 4] = b"SLE1";
const PASSWORD: &[u8; 4] = b"SLP1";
const KEY: usize = 32;
const SALT: usize = 16;
const NONCE: usize = 24;
const TAG: usize = 16;
const WRAPPED_LEN: usize = PASSWORD.len() + SALT + NONCE + KEY + TAG;

pub(crate) type Key = Zeroizing<[u8; KEY]>;

fn fill_random(bytes: &mut [u8]) -> Result<()> {
    OsRng
        .try_fill_bytes(bytes)
        .map_err(|_| anyhow!("system random source unavailable"))
}

pub(crate) fn random_key() -> Result<Key> {
    let mut key = Zeroizing::new([0; KEY]);
    fill_random(&mut key[..])?;
    Ok(key)
}

pub(crate) fn recovery_code() -> Result<Zeroizing<String>> {
    let entropy = random_key()?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(&entropy[..])))
}

fn password_key(password: &str, salt: &[u8]) -> Result<Key> {
    ensure!(!password.is_empty(), "password required");
    let params = Params::new(19 * 1024, 2, 1, Some(KEY))
        .map_err(|_| anyhow!("unsupported password derivation profile"))?;
    let mut memory = Zeroizing::new(Vec::new());
    memory
        .try_reserve_exact(params.block_count())
        .context("cannot allocate password derivation memory")?;
    memory.resize(params.block_count(), Block::new());
    let mut key = Zeroizing::new([0; KEY]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into_with_memory(
            password.as_bytes(),
            salt,
            &mut key[..],
            memory.as_mut_slice(),
        )
        .map_err(|_| anyhow!("password derivation failed"))?;
    Ok(key)
}

fn encrypt(key: &Key, header: &[u8], aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    let mut nonce = [0; NONCE];
    fill_random(&mut nonce)?;
    let mut frame = Zeroizing::new(Vec::new());
    frame
        .try_reserve_exact(header.len() + NONCE + plain.len() + TAG)
        .context("cannot allocate encrypted record")?;
    frame.extend_from_slice(header);
    frame.extend_from_slice(&nonce);
    frame.extend_from_slice(plain);
    let cipher = XChaCha20Poly1305::new((&**key).into());
    let context = Zeroizing::new([header, aad].concat());
    let tag = cipher
        .encrypt_in_place_detached(
            (&nonce).into(),
            &context,
            &mut frame[header.len() + NONCE..],
        )
        .map_err(|_| anyhow!("record encryption failed"))?;
    frame.extend_from_slice(&tag);
    Ok(std::mem::take(&mut *frame))
}

fn decrypt(key: &Key, header: &[u8], aad: &[u8], body: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let (nonce, rest) = body
        .split_first_chunk::<NONCE>()
        .context("missing record nonce")?;
    let (encrypted, tag) = rest
        .split_last_chunk::<TAG>()
        .context("missing record tag")?;
    let mut plain = Zeroizing::new(Vec::new());
    plain
        .try_reserve_exact(encrypted.len())
        .context("cannot allocate decrypted record")?;
    plain.extend_from_slice(encrypted);
    let cipher = XChaCha20Poly1305::new((&**key).into());
    let context = Zeroizing::new([header, aad].concat());
    cipher
        .decrypt_in_place_detached(nonce.into(), &context, &mut plain, tag.into())
        .map_err(|_| anyhow!("record authentication failed"))?;
    Ok(plain)
}

pub(crate) fn seal(key: &Key, aad: &[u8], plain: &[u8]) -> Result<Vec<u8>> {
    encrypt(key, DATA, aad, plain)
}

pub(crate) fn open(key: &Key, aad: &[u8], cipher: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let body = cipher
        .strip_prefix(DATA)
        .context("unsupported record format")?;
    decrypt(key, DATA, aad, body)
}

pub(crate) fn wrap(password: &str, aad: &[u8], key: &Key) -> Result<Vec<u8>> {
    let mut salt = [0; SALT];
    fill_random(&mut salt)?;
    let wrapping_key = password_key(password, &salt)?;
    let header = [PASSWORD.as_slice(), &salt].concat();
    encrypt(&wrapping_key, &header, aad, &key[..])
}

pub(crate) fn unwrap(password: &str, aad: &[u8], wrapped: &[u8]) -> Result<Key> {
    ensure!(
        wrapped.len() == WRAPPED_LEN && wrapped.starts_with(PASSWORD),
        "unsupported wrapped key format"
    );
    let (header, body) = wrapped.split_at(PASSWORD.len() + SALT);
    let wrapping_key = password_key(password, &header[PASSWORD.len()..])?;
    let recovered = decrypt(&wrapping_key, header, aad, body)?;
    let mut key = Zeroizing::new([0; KEY]);
    key.copy_from_slice(&recovered);
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_authenticate_the_full_frame_and_its_context() -> Result<()> {
        let key = random_key()?;
        let aad = b"vault/notes/one/revision";
        for plain in [b"".as_slice(), "日记\n🪴".as_bytes(), &[0, 255, 1]] {
            let mut encrypted = seal(&key, aad, plain)?;
            assert_eq!(encrypted.len(), 44 + plain.len());
            assert_ne!(encrypted, seal(&key, aad, plain)?);
            assert_eq!(open(&key, aad, &encrypted)?.as_slice(), plain);
            assert!(open(&key, b"vault/notes/two/revision", &encrypted).is_err());
            assert!(open(&random_key()?, aad, &encrypted).is_err());
            for i in 0..encrypted.len() {
                assert!(open(&key, aad, &encrypted[..i]).is_err());
                encrypted[i] ^= 1;
                assert!(open(&key, aad, &encrypted).is_err());
                encrypted[i] ^= 1;
            }
        }
        Ok(())
    }

    #[test]
    fn wrapped_key_requires_correct_password_and_scope() -> Result<()> {
        let key = random_key()?;
        let password = " 岁笺 🌿 ";
        let aad = b"vault/master";
        assert!(wrap("", aad, &key).is_err());
        let mut wrapped = wrap(password, aad, &key)?;
        assert_eq!(wrapped.len(), 92);
        let second = wrap(password, aad, &key)?;
        assert_ne!(wrapped[4..20], second[4..20]);
        assert!(unwrap(password, aad, &wrapped)?[..] == key[..]);
        assert!(unwrap(password.trim(), aad, &wrapped).is_err());
        assert!(unwrap(password, b"vault/recovery", &wrapped).is_err());
        assert!(open(&key, aad, &wrapped).is_err());
        for i in 0..wrapped.len() {
            assert!(unwrap(password, aad, &wrapped[..i]).is_err());
        }
        wrapped[4] ^= 1;
        assert!(unwrap(password, aad, &wrapped).is_err());
        wrapped[0] ^= 1;
        assert!(unwrap(password, aad, &wrapped).is_err());
        Ok(())
    }

    #[test]
    fn recovery_codes_are_independent_and_copyable() -> Result<()> {
        let first = recovery_code()?;
        let second = recovery_code()?;
        assert!(first != second);
        assert_eq!(first.len(), 43);
        assert!(
            first
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        );
        Ok(())
    }
}
