use super::*;

fn number(json: &str) -> Number {
    serde_json::from_str(json).unwrap()
}

#[test]
fn numbers_are_written_as_their_fields_say() {
    // (fields besides the value, value, written)
    let table: &[(&str, f64, &str)] = &[
        ("", 0.0, "0"),
        ("", 12500.0, "12500"),
        ("", 7.5, "8"),
        ("", -7.5, "-8"),
        ("", -0.4, "0"),
        (r#""separator": ",""#, 12500.5, "12,501"),
        (r#""separator": ",", "decimals": 1"#, 12500.5, "12,500.5"),
        (
            r#""separator": ".", "decimal_mark": ",", "decimals": 1"#,
            12500.5,
            "12.500,5",
        ),
        (r#""separator": " ""#, 12500.0, "12 500"),
        (r#""separator": ",""#, 1234567.0, "1,234,567"),
        (r#""separator": ",""#, 999.0, "999"),
        (r#""separator": ",""#, -1000.0, "-1,000"),
        (r#""decimals": 2"#, 3.5, "3.50"),
        (r#""decimals": 2"#, 0.1 + 0.2, "0.30"),
        (r#""decimals": 1"#, -0.04, "0.0"),
        (r#""pad": 3"#, 7.0, "007"),
        (r#""pad": 3"#, -7.0, "-007"),
        (r#""pad": 2"#, 123.0, "123"),
        (r#""sign": "always""#, 5.0, "+5"),
        (r#""sign": "always""#, -5.0, "-5"),
        (r#""sign": "always""#, 0.0, "0"),
        (r#""form": "compact""#, 950.0, "950"),
        (r#""form": "compact""#, 999.6, "1K"),
        (r#""form": "compact", "decimals": 1"#, 1234.0, "1.2K"),
        (r#""form": "compact", "decimals": 1"#, 1_250_000.0, "1.3M"),
        (r#""form": "compact", "decimals": 1"#, 999_960.0, "1.0M"),
        (
            r#""form": "compact", "decimals": 1"#,
            3_400_000_000.0,
            "3.4B",
        ),
        (r#""form": "compact", "decimals": 1"#, -2500.0, "-2.5K"),
        (
            r#""form": "compact", "decimals": 1, "decimal_mark": ",""#,
            1500.0,
            "1,5K",
        ),
        (r#""form": "mm:ss""#, 0.0, "00:00"),
        (r#""form": "mm:ss""#, 90.0, "01:30"),
        (r#""form": "mm:ss""#, 5999.0, "99:59"),
        (r#""form": "mm:ss""#, 6000.0, "100:00"),
        (r#""form": "mm:ss", "decimals": 2"#, 61.257, "01:01.26"),
        (r#""form": "mm:ss", "pad": 1"#, 65.0, "01:05"),
        (r#""form": "mm:ss""#, -3.0, "-00:03"),
        (r#""form": "h:mm:ss""#, 3900.0, "1:05:00"),
        (r#""form": "h:mm:ss", "pad": 2"#, 59.0, "00:00:59"),
        (r#""round": "down""#, 9.99, "9"),
        (r#""round": "up""#, 9.01, "10"),
        (r#""round": "down""#, -9.01, "-10"),
        (r#""round": "down", "decimals": 1"#, 0.1 + 0.2, "0.3"),
        (r#""round": "up", "form": "mm:ss""#, 9.2, "00:10"),
    ];
    for &(fields, value, written) in table {
        let json = match fields {
            "" => format!(r#"{{"value": {value}}}"#),
            fields => format!(r#"{{"value": {value}, {fields}}}"#),
        };
        assert_eq!(number(&json).at(0.0), written, "{json}");
    }
}

#[test]
fn a_count_lands_on_its_last_key_and_never_rounds_past_it() {
    // Easing to 100 over 2 s at 30 frames a second, every rounding.
    for round in ["nearest", "down", "up"] {
        for ease in [
            "linear",
            "out",
            "out_expo",
            "in_out",
            r#"{"kind": "spring", "bounce": 0}"#,
        ] {
            let ease = match ease.starts_with('{') {
                true => ease.to_string(),
                false => format!("{ease:?}"),
            };
            let counter = number(&format!(
                r#"{{"value": [{{"t": 0, "v": 0, "ease": {ease}}}, {{"t": 2, "v": 100}}],
                    "round": "{round}"}}"#
            ));
            let shown: Vec<i64> = (0..=60)
                .map(|frame| counter.at(frame as f64 / 30.0).parse().unwrap())
                .collect();
            assert_eq!(shown[0], 0, "{round} {ease}");
            assert_eq!(shown[60], 100, "{round} {ease}");
            assert!(
                shown.iter().all(|v| (0..=100).contains(v)),
                "{round} {ease}"
            );
            assert!(shown.windows(2).all(|p| p[0] <= p[1]), "{round} {ease}");
        }
    }
    // A key that is not on a step: nothing between shows past how the key
    // itself is shown.
    let counter = number(r#"{"value": [{"t": 0, "v": 0}, {"t": 1, "v": 99.94}], "decimals": 1}"#);
    assert_eq!(counter.at(1.0), "99.9");
    assert!((0..=100).all(|n| counter.at(n as f64 / 100.0).parse::<f64>().unwrap() <= 99.9));
    // A countdown holds at zero.
    let countdown = number(r#"{"value": [{"t": 0, "v": 10}, {"t": 10, "v": 0}], "form": "mm:ss"}"#);
    assert_eq!(countdown.at(0.0), "00:10");
    assert_eq!(countdown.at(10.0), "00:00");
    assert_eq!(countdown.at(12.0), "00:00");
    // An ease that overshoots is let through: the count goes past and back.
    let back = number(r#"{"value": [{"t": 0, "v": 0, "ease": "out_back"}, {"t": 1, "v": 100}]}"#);
    assert!((1..100).any(|n| back.at(n as f64 / 100.0).parse::<i64>().unwrap() > 100));
    assert_eq!(back.at(1.0), "100");
}

#[test]
fn the_widest_values_cover_every_value_shown() {
    let counter = number(
        r#"{"value": [{"t": 0, "v": -50}, {"t": 1, "v": 12500}], "separator": ",", "decimals": 1}"#,
    );
    let widest = counter.widest();
    // None shown is longer than the longest of them.
    let longest = widest.iter().map(|w| w.chars().count()).max().unwrap();
    for n in 0..=100 {
        let shown = counter.at(n as f64 / 100.0);
        assert!(shown.chars().count() <= longest, "{shown}");
    }
    assert!(widest.contains(&"88,888.8".to_string()));
    assert!(widest.contains(&"-11.1".to_string()));
}

#[test]
fn unusable_numbers_are_named() {
    for (json, field) in [
        (
            r#"{"value": [{"t": 1, "v": 0}, {"t": 0, "v": 1}]}"#,
            "value",
        ),
        (r#"{"value": 1e16}"#, "value"),
        (r#"{"value": 1, "decimals": 7}"#, "decimals"),
        (r#"{"value": 1, "pad": 13}"#, "pad"),
        (
            r#"{"value": 1, "decimals": 1, "decimal_mark": ""}"#,
            "decimal_mark",
        ),
        (r#"{"value": 1, "separator": "1"}"#, "separator"),
    ] {
        assert_eq!(number(json).problem().map(|p| p.0), Some(field), "{json}");
    }
    assert_eq!(number(r#"{"value": 1}"#).problem(), None);
    // Written back with only what is not a default.
    let written = serde_json::to_string(&number(r#"{"value": 1, "decimal_mark": "."}"#)).unwrap();
    assert_eq!(written, r#"{"value":1.0}"#);
}
