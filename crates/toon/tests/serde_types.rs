#![cfg(all(feature = "serde", not(feature = "de_direct")))]
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fmt::Debug;
use toon_rs::{Options, decode_from_str, encode_to_string};

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
struct Meters(f64);

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
enum Shape {
    Empty,
    Circle(Meters),
    Path(Vec<i32>),
    Line(i32, i32),
    #[serde(rename = "rounded-box")]
    Box {
        width: i32,
        corners: Vec<i32>,
    },
}

#[derive(Serialize, Deserialize, Debug, PartialEq, Clone)]
struct Drawing {
    title: Option<String>,
    parent: Option<Box<Drawing>>,
    height: Meters,
    shapes: Vec<Shape>,
    pair: (i32, String),
    nested: Vec<Vec<i32>>,
}

fn drawing(parent: Option<Box<Drawing>>) -> Drawing {
    Drawing {
        title: parent.is_some().then(|| "sketch".to_string()),
        parent,
        height: Meters(2.5),
        shapes: shapes(),
        pair: (1, "one".to_string()),
        nested: vec![vec![1, 2], vec![]],
    }
}

fn shapes() -> Vec<Shape> {
    vec![
        Shape::Empty,
        Shape::Circle(Meters(1.5)),
        Shape::Path(vec![1, 2]),
        Shape::Path(vec![]),
        Shape::Line(3, 4),
        Shape::Box {
            width: 5,
            corners: vec![6],
        },
    ]
}

fn assert_round_trip<T: Serialize + DeserializeOwned + PartialEq + Debug + 'static>(value: &T) {
    let toon = encode_to_string(value, &Options::default()).unwrap();
    let back: T = decode_from_str(&toon, &Options::default())
        .unwrap_or_else(|e| panic!("{e} for {value:?}:\n{toon}"));
    assert_eq!(&back, value, "via:\n{toon}");
}

#[test]
fn enums_round_trip_at_the_root_and_in_lists() {
    for shape in shapes() {
        assert_round_trip(&shape);
        assert_round_trip(&vec![shape.clone(), shape]);
    }
}

#[test]
fn options_and_newtypes_round_trip() {
    assert_round_trip(&Some(1));
    assert_round_trip(&None::<i32>);
    assert_round_trip(&Meters(3.0));
    assert_round_trip(&(1, "two".to_string()));
    assert_round_trip(&drawing(None));
    assert_round_trip(&drawing(Some(Box::new(drawing(None)))));
}

#[cfg(feature = "json")]
#[test]
fn structs_encode_like_their_json_value() {
    use toon_rs::{ExpandPaths, KeyFolding};

    let value = drawing(Some(Box::new(drawing(None))));
    let folding = Options {
        key_folding: KeyFolding::Safe,
        expand_paths: ExpandPaths::Safe,
        ..Options::default()
    };
    for options in [Options::default(), folding] {
        let toon = encode_to_string(&value, &options).unwrap();
        let json = serde_json::to_value(&value).unwrap();
        assert_eq!(toon, encode_to_string(&json, &options).unwrap());
        assert_eq!(decode_from_str::<Drawing>(&toon, &options).unwrap(), value);
    }
}
