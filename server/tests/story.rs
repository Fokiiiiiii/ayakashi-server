use ayakashi_re::decode_strl;

#[test]
fn reads_strings_and_checks_bounds() {
    let mut data = vec![0u8; 26];
    data[..4].copy_from_slice(b"STRL");
    data[4..8].copy_from_slice(b"1.00");
    data[8..12].copy_from_slice(&2u32.to_le_bytes());
    data[16..20].copy_from_slice(&24u32.to_le_bytes());
    data[20..24].copy_from_slice(&25u32.to_le_bytes());
    data[24] = b'A';
    data[25] = 0;
    assert_eq!(decode_strl(&data).unwrap(), vec!["A", ""]);
    assert!(decode_strl(&data[..25]).is_err());
    data[20..24].copy_from_slice(&999u32.to_le_bytes());
    assert!(decode_strl(&data).is_err());
}
