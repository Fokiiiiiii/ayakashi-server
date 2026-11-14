use ayakashi_re::{pack_binary, startup_response, unpack_binary};
use rmpv::{decode::read_value, encode::write_value, Value};
use std::io::Cursor;

#[test]
fn startup_echo_uses_request_token_and_checks_digest() {
    let token: Vec<u8> = (0..48).collect();
    let request = Value::Map(vec![
        (Value::from("token"), Value::from("new-echo")),
        (Value::from("supportDataFormat"), Value::from(2)),
    ]);
    let mut bytes = Vec::new();
    write_value(&mut bytes, &request).unwrap();
    let response = startup_response(&token, &bytes, "127.0.0.1").unwrap();
    let plaintext = unpack_binary(&token, &response).unwrap();
    let result = read_value(&mut Cursor::new(plaintext)).unwrap();
    assert_eq!(result["token"].as_str(), Some("new-echo"));
    assert_eq!(result["ipAddress"].as_str(), Some("127.0.0.1"));
    let mut corrupted = pack_binary(&token, b"hello").unwrap();
    corrupted[0] ^= 1;
    assert!(unpack_binary(&token, &corrupted).is_err());
    assert!(startup_response(&token, b"bad msgpack", "127.0.0.1").is_err());
}
