#![cfg(feature = "json")]
use serde_json::{Value, json};
use toon_rs::{Options, decode_from_str};

fn decode(toon: &str) -> toon_rs::Result<Value> {
    decode_from_str(toon, &Options::default())
}

#[test]
fn large_numbers_keep_their_value() {
    assert_eq!(
        decode("[3]: 1e21,-1e21,18446744073709551616").unwrap(),
        json!([1e21, -1e21, 18446744073709551616.0])
    );
    assert_eq!(
        decode("a: 1e19").unwrap(),
        json!({"a": 10000000000000000000u64})
    );
    assert_eq!(decode("a: 1e999").unwrap(), json!({"a": "1e999"}));
}

#[test]
fn valid_documents_are_accepted() {
    let cases = [
        ("a[2]:\n\n  - 1\n  - x: 2", json!({"a": [1, {"x": 2}]})),
        ("a[1]{x,y}:\n\n  1,2", json!({"a": [{"x": 1, "y": 2}]})),
        ("a:\n\n  b: 1", json!({"a": {"b": 1}})),
        ("a:\n\nb: 1", json!({"a": {}, "b": 1})),
        (
            "a: \"x\" \nb: 1 \nc: y ",
            json!({"a": "x", "b": 1, "c": "y"}),
        ),
        ("[2]:\n  - \"x\" \n  - 1 ", json!(["x", 1])),
        (
            "[2]{id,url}:\n  1,http://x\n  2,https://y:80/z",
            json!([{"id": 1, "url": "http://x"}, {"id": 2, "url": "https://y:80/z"}]),
        ),
        (
            "t[1]{id,url}:\n  1,http://x\nnext: 1",
            json!({"t": [{"id": 1, "url": "http://x"}], "next": 1}),
        ),
        ("a: see [1]: here", json!({"a": "see [1]: here"})),
    ];
    for (toon, expected) in cases {
        assert_eq!(
            decode(toon).unwrap_or_else(|e| panic!("{e}: {toon}")),
            expected
        );
    }
}

#[test]
fn strict_mode_refuses_what_it_would_lose() {
    for toon in [
        "[1]: a\nb: 2",
        "[1]{x}:\n  1\nb: 2",
        "a: 1\n    b: 2",
        "[1]:\n  - [3]: 1,2",
        "[1]:\n  - k[3]: 1,2",
        "a: \"x\" \"y\"",
        "[2]:\n  - a: 1\n\n  - b: 2",
        "[2]:\n  - a: 1\n\n    b: 2\n  - 3",
    ] {
        assert!(
            decode(toon).is_err(),
            "accepted as {:?}: {toon}",
            decode(toon)
        );
    }
}
