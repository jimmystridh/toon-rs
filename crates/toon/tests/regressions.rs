#![cfg(feature = "json")]
use serde_json::{Value, json};
use toon_rs::{Delimiter, ExpandPaths, KeyFolding, Options, decode_from_str, encode_to_string};

fn decode(toon: &str) -> toon_rs::Result<Value> {
    decode_from_str(toon, &Options::default())
}

fn assert_round_trip(value: &Value, options: &Options) {
    let toon = encode_to_string(value, options).unwrap();
    let back: Value = decode_from_str(&toon, options)
        .unwrap_or_else(|e| panic!("{e} in own output for {value}:\n{toon}"));
    assert_eq!(&back, value, "via:\n{toon}");
}

#[test]
fn own_output_reads_back_unchanged() {
    let values = [
        json!({"a": {}, "b": 1}),
        json!({"a": {"b": {}, "c": 1}, "d": {}}),
        json!([{"a": {}, "b": 1}]),
        json!([{"a": {"x": {}}, "b": [], "c": {}}, {"a": 1}]),
        json!([{"items": []}, {"x": 1}]),
        json!({"items": [], "x": [{"y": []}, {"z": 2}]}),
        json!([{}]),
        json!([{}, {}, {"a": {}}]),
        json!({"list": [{}, 1, []]}),
        json!([[], [[]], [[1], [{"a": [{}]}]]]),
        json!([{"v": "x|y"}, {"v": "x,y"}, {"v": "x\ty"}]),
        json!([{"v": "http://x"}, {"v": "a: b"}]),
        json!([{"t": [{"a": 1}, {"a": 2}], "u": {"v": {"w": [1, {"x": 2}]}}}]),
        json!("@foo"),
        json!("@,foo"),
        json!("@|foo"),
        json!({"@type": "@id", "k": ["@,a", "b"]}),
        json!({"a.b-c": 1, ".5": 2, "x.y": {"p.q": 3}}),
        json!([{"a.b": 1}, {"a.b": 2}]),
        json!({"\u{200B}a.b": 1, "\u{200B}c": 2}),
        json!({"big": [10000000000000000000u64, u64::MAX, i64::MIN]}),
    ];
    for delimiter in [Delimiter::Comma, Delimiter::Tab, Delimiter::Pipe] {
        for indent in [2, 4] {
            let options = Options {
                delimiter,
                indent,
                ..Options::default()
            };
            for value in &values {
                assert_round_trip(value, &options);
            }
        }
    }
}

#[test]
fn folded_keys_expand_to_the_original() {
    let options = Options {
        key_folding: KeyFolding::Safe,
        expand_paths: ExpandPaths::Safe,
        ..Options::default()
    };
    for value in [
        json!({"a": {"b": {"c": 1}}}),
        json!({"a": {"b": 1}, "x.y-z": 2, "\u{200B}z": 3, "\u{200B}p.q": 4}),
        json!([{"id": 1, "a": {"b": {"c": [1, 2]}}}]),
        json!({"a": {"b": {}}, "c": {}}),
    ] {
        assert_round_trip(&value, &options);
    }
}

#[test]
fn colliding_keys_are_not_folded_in_list_items() {
    let options = Options {
        key_folding: KeyFolding::Safe,
        ..Options::default()
    };
    assert_round_trip(&json!([{"id": 1, "a": {"b": 1}, "a.b": 2}]), &options);
    assert_round_trip(&json!([{"a": {"b": 1}, "a.b": 2}]), &options);
}

#[test]
fn numbers_are_canonical_everywhere() {
    let value = json!({
        "a": 84.0,
        "list": [84.0, 1e20, 1e-7, -0.0, 1.5],
        "table": [{"n": 1e3}, {"n": 2.50}],
        "mixed": [2.0, {"n": 3.0}, {"m": {"n": 4.0}, "o": 5.0}]
    });
    let toon = encode_to_string(&value, &Options::default()).unwrap();
    assert_eq!(
        toon,
        "a: 84
list[5]: 84,100000000000000000000,0.0000001,0,1.5
table[2]{n}:
  1000
  2.5
mixed[3]:
  - 2
  - n: 3
  - m:
      n: 4
    o: 5"
    );
    assert_eq!(
        encode_to_string(&json!([1.0, 2.0]), &Options::default()).unwrap(),
        "[2]: 1,2"
    );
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
