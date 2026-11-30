//! Ditto's message encryption (`CEncryption`, EncryptDecrypt/Encryption.cpp).
//!
//! Every piece that crosses the network (each `CSendInfo` and each clipboard format) is one
//! such message: a 140-byte header followed by the data encrypted with AES-256 in CBC mode.
//! The scheme is the one of KeePass 1.x databases, from which the code descends:
//!
//! ```text
//!   0  aHeaderHash[32]    SHA-256 of bytes 32..140
//!  32  dwSignature1       0x139C5AFE (little-endian)
//!  36  dwSignature2       0xBF3562DA
//!  40  aMasterSeed[16]    random
//!  56  aEncryptionIV[16]  random
//!  72  aContentsHash[32]  SHA-256 of the data before encryption
//! 104  aMasterSeed2[32]   random
//! 136  dwKeyEncRounds     100,000 in every Ditto build
//! 140  the data, AES-256-CBC, padded to the next 16 bytes (always 1 to 16 padding bytes,
//!      each holding the number of padding bytes)
//! ```
//!
//! The key is derived from the password like this: `master = SHA-256(password)` (the bytes
//! of the UTF-8 password); both halves of `master` are encrypted `dwKeyEncRounds` times with
//! AES-256 in ECB mode keyed with `aMasterSeed2`; the result is hashed with SHA-256; the key
//! is `SHA-256(aMasterSeed ‖ that hash)`.
//!
//! What this gives and what it does not: without the password the data cannot be read, and a
//! receiver rejects data that does not decrypt to the announced contents hash. There is no
//! message authentication code and no replay protection. Someone who records the traffic can
//! send the same clips again, and can try passwords against the recording at leisure. It is
//! Ditto's protocol, kept byte for byte so the two programs understand each other: meant for
//! a network one trusts, with a password that is not easy to guess.
//!
//! The round count arrives from the network, so it is capped before any work is done
//! ([`MAX_KEY_ROUNDS`]).

use aes::Aes256;
use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{Array, BlockCipherEncrypt, BlockModeDecrypt, BlockModeEncrypt, KeyInit, KeyIvInit};
use sha2::{Digest, Sha256};

use super::NetError;

/// `sizeof(TD_TLHEADER)`, which is declared with `#pragma pack(1)`.
pub const HEADER_LEN: usize = 140;
/// `TD_STD_KEYENCROUNDS`: what Ditto writes into every message.
pub const STD_KEY_ROUNDS: u32 = 100_000;
/// The most key rounds accepted from a sender. Ditto obeys whatever number the header holds,
/// which lets anyone who can reach the port keep a processor busy for minutes with one small
/// message; no Ditto build sends anything but [`STD_KEY_ROUNDS`].
pub const MAX_KEY_ROUNDS: u32 = STD_KEY_ROUNDS;

const SIGNATURE_1: u32 = 0x139C_5AFE;
const SIGNATURE_2: u32 = 0xBF35_62DA;
const BLOCK: usize = 16;

const OFFSET_SIGNATURE_1: usize = 32;
const OFFSET_SIGNATURE_2: usize = 36;
const OFFSET_MASTER_SEED: usize = 40;
const OFFSET_IV: usize = 56;
const OFFSET_CONTENTS_HASH: usize = 72;
const OFFSET_MASTER_SEED_2: usize = 104;
const OFFSET_ROUNDS: usize = 136;

/// The random part of one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seeds {
    pub master_seed: [u8; 16],
    pub iv: [u8; 16],
    pub master_seed2: [u8; 32],
}

impl Seeds {
    /// Fresh seeds from the operating system's random number generator.
    pub fn random() -> Result<Seeds, NetError> {
        let mut bytes = [0u8; 64];
        getrandom::fill(&mut bytes).map_err(|e| NetError::Random(e.to_string()))?;
        Ok(Seeds::from_bytes(&bytes))
    }

    /// Seeds from 64 bytes in the order `CEncryption::Encrypt` draws them: master seed, IV,
    /// second master seed.
    pub fn from_bytes(bytes: &[u8; 64]) -> Seeds {
        let mut seeds = Seeds { master_seed: [0; 16], iv: [0; 16], master_seed2: [0; 32] };
        seeds.master_seed.copy_from_slice(&bytes[..16]);
        seeds.iv.copy_from_slice(&bytes[16..32]);
        seeds.master_seed2.copy_from_slice(&bytes[32..]);
        seeds
    }
}

/// The size of the message that `plain_len` bytes become.
pub const fn encrypted_len(plain_len: usize) -> usize {
    HEADER_LEN + (plain_len / BLOCK + 1) * BLOCK
}

fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update(part);
    }
    hasher.finalize().into()
}

/// The bytes Ditto hashes for a password: it treats it as a C string, so it ends at a NUL.
fn password_bytes(password: &str) -> Result<&[u8], NetError> {
    let bytes = password.as_bytes();
    let bytes = &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())];
    if bytes.is_empty() { Err(NetError::NoPassword) } else { Ok(bytes) }
}

/// `CEncryption::_TransformMasterKey` followed by the final hash with the master seed.
fn derive_key(password: &[u8], master_seed: &[u8], master_seed2: &[u8; 32], rounds: u32) -> [u8; 32] {
    let master = sha256(&[password]);
    let cipher = Aes256::new(&Array::from(*master_seed2));
    let (mut low, mut high) = ([0u8; BLOCK], [0u8; BLOCK]);
    low.copy_from_slice(&master[..BLOCK]);
    high.copy_from_slice(&master[BLOCK..]);
    let mut halves = [Array::from(low), Array::from(high)];
    for _ in 0..rounds {
        cipher.encrypt_blocks(&mut halves);
    }
    let transformed = sha256(&[&halves[0], &halves[1]]);
    sha256(&[master_seed, &transformed])
}

/// Encrypt `plain` as Ditto does, with fresh random seeds.
pub fn encrypt(plain: &[u8], password: &str, rounds: u32) -> Result<Vec<u8>, NetError> {
    encrypt_with(plain, password, rounds, &Seeds::random()?)
}

/// Encrypt with given seeds. The output depends only on the arguments, which is how the
/// reference messages made by Ditto's own code are reproduced in the tests.
pub fn encrypt_with(plain: &[u8], password: &str, rounds: u32, seeds: &Seeds) -> Result<Vec<u8>, NetError> {
    let password = password_bytes(password)?;
    if plain.is_empty() {
        // `CEncryption::Encrypt` refuses empty input; Ditto then leaves that format out.
        return Err(NetError::Protocol("there is nothing to encrypt".into()));
    }
    if rounds > MAX_KEY_ROUNDS {
        return Err(NetError::TooManyRounds(rounds));
    }
    // Ditto's lengths are 32-bit signed integers.
    if plain.len() > i32::MAX as usize - HEADER_LEN - BLOCK {
        return Err(NetError::TooLarge { what: "the data", size: plain.len() as u64, limit: i32::MAX as u64 });
    }
    let key = derive_key(password, &seeds.master_seed, &seeds.master_seed2, rounds);

    let total = encrypted_len(plain.len());
    let mut out = Vec::with_capacity(total);
    out.resize(HEADER_LEN, 0);
    out[OFFSET_SIGNATURE_1..OFFSET_SIGNATURE_2].copy_from_slice(&SIGNATURE_1.to_le_bytes());
    out[OFFSET_SIGNATURE_2..OFFSET_MASTER_SEED].copy_from_slice(&SIGNATURE_2.to_le_bytes());
    out[OFFSET_MASTER_SEED..OFFSET_IV].copy_from_slice(&seeds.master_seed);
    out[OFFSET_IV..OFFSET_CONTENTS_HASH].copy_from_slice(&seeds.iv);
    out[OFFSET_CONTENTS_HASH..OFFSET_MASTER_SEED_2].copy_from_slice(&sha256(&[plain]));
    out[OFFSET_MASTER_SEED_2..OFFSET_ROUNDS].copy_from_slice(&seeds.master_seed2);
    out[OFFSET_ROUNDS..HEADER_LEN].copy_from_slice(&rounds.to_le_bytes());
    let header_hash = sha256(&[&out[OFFSET_SIGNATURE_1..HEADER_LEN]]);
    out[..OFFSET_SIGNATURE_1].copy_from_slice(&header_hash);

    out.extend_from_slice(plain);
    out.resize(total, 0);
    cbc::Encryptor::<Aes256>::new(&Array::from(key), &Array::from(seeds.iv))
        .encrypt_padded::<Pkcs7>(&mut out[HEADER_LEN..], plain.len())
        .map_err(|_| NetError::Protocol("could not pad the data".into()))?;
    Ok(out)
}

/// The header of a message, checked as far as that is possible without a password.
struct Header<'a> {
    master_seed: &'a [u8],
    iv: [u8; 16],
    contents_hash: &'a [u8],
    master_seed2: [u8; 32],
    rounds: u32,
    ciphertext: &'a [u8],
}

impl<'a> Header<'a> {
    fn parse(message: &'a [u8]) -> Result<Header<'a>, NetError> {
        if message.len() < HEADER_LEN {
            return Err(NetError::NotDitto("it is shorter than the header"));
        }
        let (header, ciphertext) = message.split_at(HEADER_LEN);
        if header[..OFFSET_SIGNATURE_1] != sha256(&[&header[OFFSET_SIGNATURE_1..]]) {
            return Err(NetError::NotDitto("the header hash does not match"));
        }
        let u32_at = |offset: usize| u32::from_le_bytes([header[offset], header[offset + 1], header[offset + 2], header[offset + 3]]);
        if u32_at(OFFSET_SIGNATURE_1) != SIGNATURE_1 || u32_at(OFFSET_SIGNATURE_2) != SIGNATURE_2 {
            return Err(NetError::NotDitto("the signature is not Ditto's"));
        }
        let rounds = u32_at(OFFSET_ROUNDS);
        if rounds > MAX_KEY_ROUNDS {
            return Err(NetError::TooManyRounds(rounds));
        }
        if ciphertext.is_empty() || ciphertext.len() % BLOCK != 0 {
            return Err(NetError::NotDitto("the encrypted part is not a whole number of blocks"));
        }
        let mut iv = [0u8; 16];
        iv.copy_from_slice(&header[OFFSET_IV..OFFSET_CONTENTS_HASH]);
        let mut master_seed2 = [0u8; 32];
        master_seed2.copy_from_slice(&header[OFFSET_MASTER_SEED_2..OFFSET_ROUNDS]);
        Ok(Header {
            master_seed: &header[OFFSET_MASTER_SEED..OFFSET_IV],
            iv,
            contents_hash: &header[OFFSET_CONTENTS_HASH..OFFSET_MASTER_SEED_2],
            master_seed2,
            rounds,
            ciphertext,
        })
    }

    fn open(&self, password: &str) -> Result<Vec<u8>, NetError> {
        let password = password_bytes(password)?;
        let key = derive_key(password, self.master_seed, &self.master_seed2, self.rounds);
        let mut plain = self.ciphertext.to_vec();
        let len = cbc::Decryptor::<Aes256>::new(&Array::from(key), &Array::from(self.iv))
            .decrypt_padded::<Pkcs7>(&mut plain)
            .map_err(|_| NetError::WrongPassword)?
            .len();
        plain.truncate(len);
        if sha256(&[&plain]).as_slice() != self.contents_hash {
            return Err(NetError::WrongPassword);
        }
        Ok(plain)
    }
}

/// Decrypt one message (`CEncryption::Decrypt`).
pub fn decrypt(message: &[u8], password: &str) -> Result<Vec<u8>, NetError> {
    Header::parse(message)?.open(password)
}

/// Decrypt with whichever of `passwords` fits, trying them in the given order (Ditto tries
/// its own password and then the "receive passwords"). Returns the data and the position of
/// the password that worked. Empty passwords are skipped.
pub fn decrypt_any<'p>(message: &[u8], passwords: impl IntoIterator<Item = &'p str>) -> Result<(Vec<u8>, usize), NetError> {
    let header = Header::parse(message)?;
    let mut tried = false;
    for (index, password) in passwords.into_iter().enumerate() {
        match header.open(password) {
            Ok(plain) => return Ok((plain, index)),
            Err(NetError::NoPassword) => {}
            Err(NetError::WrongPassword) => tried = true,
            Err(e) => return Err(e),
        }
    }
    Err(if tried { NetError::WrongPassword } else { NetError::NoPassword })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Few rounds, so that the tests that do not need Ditto's own number stay quick.
    const ROUNDS: u32 = 3;

    fn seeds(fill: u8) -> Seeds {
        let mut bytes = [0u8; 64];
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = fill.wrapping_add(i as u8);
        }
        Seeds::from_bytes(&bytes)
    }

    #[test]
    fn what_is_encrypted_comes_back() {
        for len in [1usize, 15, 16, 17, 31, 32, 33, 360, 5000] {
            let plain: Vec<u8> = (0..len).map(|i| (i * 7 + 3) as u8).collect();
            let message = encrypt(&plain, "pass", ROUNDS).unwrap();
            assert_eq!(message.len(), encrypted_len(len), "{len}");
            assert_eq!(decrypt(&message, "pass").unwrap(), plain, "{len}");
        }
    }

    #[test]
    fn sizes_are_those_of_ditto() {
        // 1 to 16 bytes of padding, never none.
        assert_eq!(encrypted_len(1), 156);
        assert_eq!(encrypted_len(15), 156);
        assert_eq!(encrypted_len(16), 172);
        // ENCRYPTED_SIZE_CSENDINFO in RecieveSocket.cpp: a 360-byte CSendInfo.
        assert_eq!(encrypted_len(360), 508);
    }

    #[test]
    fn the_header_is_laid_out_as_td_tlheader() {
        let s = seeds(0x40);
        let message = encrypt_with(b"sixteen byte msg", "pass", ROUNDS, &s).unwrap();
        assert_eq!(&message[32..36], &[0xFE, 0x5A, 0x9C, 0x13]);
        assert_eq!(&message[36..40], &[0xDA, 0x62, 0x35, 0xBF]);
        assert_eq!(&message[40..56], &s.master_seed);
        assert_eq!(&message[56..72], &s.iv);
        assert_eq!(&message[72..104], &sha256(&[b"sixteen byte msg"]));
        assert_eq!(&message[104..136], &s.master_seed2);
        assert_eq!(&message[136..140], &ROUNDS.to_le_bytes());
        assert_eq!(&message[..32], &sha256(&[&message[32..140]]));
        // The same seeds give the same bytes; other seeds do not.
        assert_eq!(encrypt_with(b"sixteen byte msg", "pass", ROUNDS, &s).unwrap(), message);
        assert_ne!(encrypt_with(b"sixteen byte msg", "pass", ROUNDS, &seeds(0x41)).unwrap(), message);
        // Two messages with random seeds differ.
        assert_ne!(encrypt(b"x", "pass", ROUNDS).unwrap(), encrypt(b"x", "pass", ROUNDS).unwrap());
    }

    #[test]
    fn a_wrong_password_is_refused() {
        let message = encrypt(b"secret text", "right", ROUNDS).unwrap();
        assert!(matches!(decrypt(&message, "wrong"), Err(NetError::WrongPassword)));
        assert!(matches!(decrypt(&message, "Right"), Err(NetError::WrongPassword)));
        assert!(matches!(decrypt(&message, "right "), Err(NetError::WrongPassword)));
        assert_eq!(decrypt(&message, "right").unwrap(), b"secret text");
    }

    #[test]
    fn an_empty_password_is_refused_both_ways() {
        assert!(matches!(encrypt(b"x", "", ROUNDS), Err(NetError::NoPassword)));
        let message = encrypt(b"x", "p", ROUNDS).unwrap();
        assert!(matches!(decrypt(&message, ""), Err(NetError::NoPassword)));
        // Ditto reads the password as a C string: it ends at a NUL.
        assert!(matches!(encrypt(b"x", "\0abc", ROUNDS), Err(NetError::NoPassword)));
        assert_eq!(decrypt(&encrypt(b"x", "ab\0cd", ROUNDS).unwrap(), "ab").unwrap(), b"x");
    }

    #[test]
    fn empty_data_is_refused() {
        assert!(encrypt(b"", "p", ROUNDS).is_err());
    }

    #[test]
    fn passwords_are_tried_in_order() {
        let message = encrypt(b"clip", "second", ROUNDS).unwrap();
        assert_eq!(decrypt_any(&message, ["first", "second", "third"]).unwrap(), (b"clip".to_vec(), 1));
        assert_eq!(decrypt_any(&message, ["", "second"]).unwrap(), (b"clip".to_vec(), 1));
        assert!(matches!(decrypt_any(&message, ["first", "third"]), Err(NetError::WrongPassword)));
        assert!(matches!(decrypt_any(&message, ["", ""]), Err(NetError::NoPassword)));
        assert!(matches!(decrypt_any(&message, [] as [&str; 0]), Err(NetError::NoPassword)));
    }

    #[test]
    fn any_changed_byte_is_noticed() {
        let plain: Vec<u8> = (0..100u8).collect();
        let message = encrypt(&plain, "pass", ROUNDS).unwrap();
        for position in 0..message.len() {
            let mut damaged = message.clone();
            damaged[position] ^= 0x01;
            assert!(decrypt(&damaged, "pass").is_err(), "a change at byte {position} went unnoticed");
        }
    }

    #[test]
    fn cut_off_and_lengthened_messages_are_refused() {
        let message = encrypt(&[7u8; 100], "pass", ROUNDS).unwrap();
        for len in 0..message.len() {
            assert!(decrypt(&message[..len], "pass").is_err(), "{len} bytes were accepted");
        }
        let mut longer = message.clone();
        longer.extend_from_slice(&[0u8; 16]);
        assert!(decrypt(&longer, "pass").is_err());
        longer.push(0);
        assert!(decrypt(&longer, "pass").is_err());
    }

    /// A header with a correct hash can be made by anyone: the hash is not keyed.
    fn forged(rounds: u32, ciphertext_len: usize) -> Vec<u8> {
        let mut message = vec![0u8; HEADER_LEN + ciphertext_len];
        message[32..36].copy_from_slice(&SIGNATURE_1.to_le_bytes());
        message[36..40].copy_from_slice(&SIGNATURE_2.to_le_bytes());
        message[136..140].copy_from_slice(&rounds.to_le_bytes());
        let hash = sha256(&[&message[32..140]]);
        message[..32].copy_from_slice(&hash);
        message
    }

    #[test]
    fn a_huge_round_count_is_refused_before_any_work() {
        for rounds in [MAX_KEY_ROUNDS + 1, 1_000_000, 0x7fff_ffff, u32::MAX] {
            let started = std::time::Instant::now();
            assert!(matches!(decrypt(&forged(rounds, 368), "pass"), Err(NetError::TooManyRounds(r)) if r == rounds));
            assert!(started.elapsed() < std::time::Duration::from_secs(1), "{rounds} rounds were worked on");
        }
        assert!(matches!(encrypt(b"x", "p", MAX_KEY_ROUNDS + 1), Err(NetError::TooManyRounds(_))));
        // The limit itself, which is what Ditto sends, is accepted (and then fails on the password).
        assert!(matches!(decrypt(&forged(ROUNDS, 368), "pass"), Err(NetError::WrongPassword)));
    }

    #[test]
    fn random_bytes_are_refused_without_panicking() {
        // A small generator with a fixed start, so a failure can be repeated.
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for round in 0..2000 {
            let len = (next() % 700) as usize;
            let noise: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            assert!(decrypt(&noise, "pass").is_err(), "noise {round} was accepted");
        }
        // Valid headers followed by noise, in every length around the block size.
        for len in 0..80 {
            let mut message = forged(ROUNDS, len);
            for b in &mut message[HEADER_LEN..] {
                *b = next() as u8;
            }
            assert!(decrypt(&message, "pass").is_err(), "forged message with {len} bytes was accepted");
        }
    }
}
