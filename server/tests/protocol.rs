use ayakashi_re::{encode_s32, token_key_iv};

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
