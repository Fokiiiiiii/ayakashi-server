use ayakashi_re::{decode_evsc, encode_s32, token_key_iv};

#[test]
fn integer_encodings_match_client_boundaries() {
    for (n, expected) in [
        (-33, vec![0xd0, 0xdf]),
        (-32, vec![0xe0]),
        (127, vec![0x7f]),
        (128, vec![0xcc, 0x80]),
        (256, vec![0xcd, 1, 0]),
        (-129, vec![0xd1, 0xff, 0x7f]),
        (65536, vec![0xce, 0, 1, 0, 0]),
    ] {
        assert_eq!(encode_s32(n), expected);
    }
}

#[test]
fn token_permutation_and_length_validation() {
    let token: Vec<u8> = (0..48).collect();
    let (key, iv) = token_key_iv(&token).unwrap();
    assert_eq!(key[0], 4);
    assert_eq!(key[31], 1);
    assert_eq!(iv[0], 35);
    assert_eq!(iv[15], 32);
    assert!(token_key_iv(&token[..47]).is_err());
}

#[test]
fn evsc_decodes_command_and_rejects_truncation() {
    let mut data = vec![0; 52];
    data[..4].copy_from_slice(b"EVSC");
    data[4..8].copy_from_slice(b"4.00");
    data[8..12].copy_from_slice(&44u32.to_le_bytes());
    data[12..16].copy_from_slice(&1u32.to_le_bytes());
    data[44..48].copy_from_slice(&0x12345600u32.to_le_bytes());
    data[48..52].copy_from_slice(&0x00020015u32.to_le_bytes());
    let commands = decode_evsc(&data).unwrap();
    assert_eq!(commands[0].kind, 0);
    assert_eq!(commands[0].debug_offset, 0x123456);
    assert_eq!(commands[0].parameter, 0x00020015);
    assert!(decode_evsc(&data[..51]).is_err());
}
