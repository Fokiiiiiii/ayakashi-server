//! Protocol and local services recovered from the Android client.

pub mod battle;
pub mod cdn;
pub mod equipment;
pub mod roster;
pub mod scenario;
pub mod vm;
pub mod game;
pub mod gacha;
mod home;
pub mod sdk;

use aes::Aes256;
use base64::{engine::general_purpose::URL_SAFE, Engine};
use cbc::cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub fn pack_binary(token: &[u8], plaintext: &[u8]) -> Result<Vec<u8>, &'static str> {
    let (key, iv) = token_key_iv(token)?;
    let mut encrypted = cbc::Encryptor::<Aes256>::new(&key.into(), &iv.into())
        .encrypt_padded_vec_mut::<Pkcs7>(plaintext);
    let hash = Sha256::digest(&encrypted);
    encrypted.extend_from_slice(&hash);
    Ok(encrypted)
}

pub fn unpack_binary(token: &[u8], data: &[u8]) -> Result<Vec<u8>, &'static str> {
    let (key, iv) = token_key_iv(token)?;
    let (ciphertext, hash) = data.split_at(data.len().checked_sub(32).ok_or("missing hash")?);
    let expected = Sha256::digest(ciphertext);
    if expected.as_slice().ct_eq(hash).unwrap_u8() != 1 {
        return Err("hash mismatch");
    }
    cbc::Decryptor::<Aes256>::new(&key.into(), &iv.into())
        .decrypt_padded_vec_mut::<Pkcs7>(ciphertext)
        .map_err(|_| "invalid ciphertext or padding")
}

pub fn startup_response(
    token: &[u8],
    plaintext: &[u8],
    ip_address: &str,
) -> Result<Vec<u8>, &'static str> {
    let mut cursor = std::io::Cursor::new(plaintext);
    let request = rmpv::decode::read_value(&mut cursor).map_err(|_| "invalid MessagePack")?;
    if cursor.position() != plaintext.len() as u64 {
        return Err("trailing MessagePack data");
    }
    let echo = request["token"].as_str().ok_or("missing echo token")?;
    let response = rmpv::Value::Map(vec![
        (
            rmpv::Value::from("ipAddress"),
            rmpv::Value::from(ip_address),
        ),
        (rmpv::Value::from("token"), rmpv::Value::from(echo)),
    ]);
    let mut bytes = Vec::new();
    rmpv::encode::write_value(&mut bytes, &response).map_err(|_| "encoding failed")?;
    pack_binary(token, &bytes)
}

pub fn pack_text(token: &[u8], plaintext: &[u8]) -> Result<(String, String), &'static str> {
    let (key, iv) = token_key_iv(token)?;
    let encrypted = cbc::Encryptor::<Aes256>::new(&key.into(), &iv.into())
        .encrypt_padded_vec_mut::<Pkcs7>(plaintext);
    let encoded = URL_SAFE.encode(encrypted).replace('=', ".");
    let digest = Sha256::digest(encoded.as_bytes());
    let hash = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok((encoded, hash))
}

pub fn unpack_text(token: &[u8], data: &str, hash: &str) -> Result<Vec<u8>, &'static str> {
    let (key, iv) = token_key_iv(token)?;
    let digest = Sha256::digest(data.as_bytes());
    let expected: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    if expected.as_bytes().ct_eq(hash.as_bytes()).unwrap_u8() != 1 {
        return Err("hash mismatch");
    }
    let decoded = URL_SAFE
        .decode(data.replace('.', "="))
        .map_err(|_| "invalid base64")?;
    cbc::Decryptor::<Aes256>::new(&key.into(), &iv.into())
        .decrypt_padded_vec_mut::<Pkcs7>(&decoded)
        .map_err(|_| "invalid ciphertext or padding")
}

pub fn decode_strl(data: &[u8]) -> Result<Vec<String>, &'static str> {
    if data.len() < 16 || &data[..4] != b"STRL" {
        return Err("invalid STRL header");
    }
    let count = u32::from_le_bytes(data[8..12].try_into().map_err(|_| "bad count")?) as usize;
    let end = count
        .checked_mul(4)
        .and_then(|n| n.checked_add(16))
        .ok_or("offset table overflow")?;
    let offsets = data.get(16..end).ok_or("truncated offset table")?;
    let mut result = Vec::with_capacity(count);
    for entry in offsets.as_chunks::<4>().0 {
        let offset = u32::from_le_bytes(*entry) as usize;
        let tail = data.get(offset..).ok_or("string offset out of bounds")?;
        let length = tail
            .iter()
            .position(|&c| c == 0)
            .ok_or("unterminated string")?;
        let value = std::str::from_utf8(&tail[..length]).map_err(|_| "invalid UTF-8")?;
        result.push(value.to_owned());
    }
    Ok(result)
}

pub fn token_key_iv(token: &[u8]) -> Result<([u8; 32], [u8; 16]), &'static str> {
    if token.len() != 48 {
        return Err("token must be exactly 48 bytes");
    }
    let mut key = [0; 32];
    let mut iv = [0; 16];
    for (i, value) in key.iter_mut().enumerate() {
        *value = token[(4 + 3 * i) % 32];
    }
    for (i, value) in iv.iter_mut().enumerate() {
        *value = token[32 + (3 + 3 * i) % 16];
    }
    Ok((key, iv))
}

pub fn encode_s32(value: i32) -> Vec<u8> {
    match value {
        -32..=127 => vec![value as u8],
        -128..=-33 => vec![0xd0, value as u8],
        -32768..=-129 => {
            let mut v = vec![0xd1];
            v.extend_from_slice(&(value as i16).to_be_bytes());
            v
        }
        i32::MIN..=-32769 => {
            let mut v = vec![0xd2];
            v.extend_from_slice(&value.to_be_bytes());
            v
        }
        128..=255 => vec![0xcc, value as u8],
        256..=65535 => {
            let mut v = vec![0xcd];
            v.extend_from_slice(&(value as u16).to_be_bytes());
            v
        }
        _ => {
            let mut v = vec![0xce];
            v.extend_from_slice(&(value as u32).to_be_bytes());
            v
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct EvscCommand {
    pub kind: u8,
    pub debug_offset: u32,
    pub parameter: u32,
}

pub fn decode_evsc(data: &[u8]) -> Result<Vec<EvscCommand>, &'static str> {
    if data.len() < 44 || &data[..4] != b"EVSC" || &data[4..8] < b"4.00" {
        return Err("invalid or unsupported EVSC header");
    }
    let offset = u32::from_le_bytes(data[8..12].try_into().map_err(|_| "bad offset")?) as usize;
    let count = u32::from_le_bytes(data[12..16].try_into().map_err(|_| "bad count")?) as usize;
    let size = count.checked_mul(8).ok_or("command size overflow")?;
    let end = offset.checked_add(size).ok_or("command offset overflow")?;
    let bytes = data.get(offset..end).ok_or("truncated commands")?;
    let mut commands = Vec::with_capacity(count);
    for chunk in bytes.as_chunks::<8>().0 {
        let head = u32::from_le_bytes(chunk[..4].try_into().map_err(|_| "bad command")?);
        let parameter = u32::from_le_bytes(chunk[4..].try_into().map_err(|_| "bad command")?);
        commands.push(EvscCommand {
            kind: head as u8,
            debug_offset: head >> 8,
            parameter,
        });
    }
    Ok(commands)
}
