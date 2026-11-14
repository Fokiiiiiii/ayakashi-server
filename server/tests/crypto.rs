use ayakashi_re::{pack_text, unpack_text};

#[test]
fn text_envelope_matches_independent_aes_vector() {
    let token: Vec<u8> = (0..48).collect();
    let (data, hash) = pack_text(&token, b"hello").unwrap();
    assert_eq!(data, "n4JMdc21SVn1phZEmUhIKw..");
    assert_eq!(
        hash,
        "549730f736caccff46cc7f8f08c27fc9fb560cbcabf0c3c57a64fa9b34eeccbc"
    );
    assert_eq!(unpack_text(&token, &data, &hash).unwrap(), b"hello");
    assert!(unpack_text(&token, &data, &"0".repeat(64)).is_err());
    assert!(unpack_text(&token[..47], &data, &hash).is_err());
}
