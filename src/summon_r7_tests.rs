use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn summon_rejects_underflow_and_malformed_numbers_with_qml_parity() {
    let dir = TestDir::new("summon-r7-numbers");
    let summon = Summon::at(dir.path());
    fs::create_dir_all(summon.summon.parent().unwrap()).unwrap();

    let tiny_underflow = format!("{{\"summon\":0.{}1,\"epoch\":\"E1\"}}", "0".repeat(400));
    let rejected = [
        r#"{"summon":1e-400,"epoch":"E1"}"#,
        r#"{"summon":-1e-400,"epoch":"E1"}"#,
        r#"{"summon":2.4e-324,"epoch":"E1"}"#,
        tiny_underflow.as_str(),
        r#"{"summon":1,"epoch":1e-400,"epoch":"E1"}"#,
        r#"{"summon":1,"epoch":-1e-400,"epoch":"E1"}"#,
        r#"{"summon":99.,"epoch":"E1"}"#,
        r#"{"summon":99.e0,"epoch":"E1"}"#,
        r#"{"summon":.5,"epoch":"E1"}"#,
        r#"{"summon":+1,"epoch":"E1"}"#,
        r#"{"summon":01,"epoch":"E1"}"#,
        r#"{"summon":1e,"epoch":"E1"}"#,
        r#"{"summon":1,"epoch":99.,"epoch":"E1"}"#,
        r#"{"summon":1e400,"epoch":"E1"}"#,
    ];
    for bad in rejected {
        assert!(crate::persistdoc::parse_summon(bad).is_err(), "parse_summon must reject {}", bad);
        fs::write(&summon.summon, bad).unwrap();
        assert!(summon.ring().unwrap_err().contains("left unchanged"), "ring must refuse {}", bad);
        assert_eq!(fs::read_to_string(&summon.summon).unwrap(), bad);
    }

    let accepted = [
        (r#"{"summon":99.0,"epoch":"E1"}"#, 99.0, 100, "E1"),
        (r#"{"summon":99e0,"epoch":"E1"}"#, 99.0, 100, "E1"),
        (r#"{"summon":0,"epoch":"E1"}"#, 0.0, 1, "E1"),
        (r#"{"summon":-0,"epoch":"E1"}"#, 0.0, 1, "E1"),
        (r#"{"summon":0.0,"epoch":"E1"}"#, 0.0, 1, "E1"),
        (r#"{"summon":0e-400,"epoch":"E1"}"#, 0.0, 1, "E1"),
        (r#"{"summon":0.0e-400,"epoch":"E1"}"#, 0.0, 1, "E1"),
        (r#"{"summon":0e400,"epoch":"E1"}"#, 0.0, 1, "E1"),
        (r#"{"summon":1,"epoch":2.5e-324,"epoch":"E1"}"#, 1.0, 2, "E1"),
        (r#"{"summon":99,"epoch":"a.99..1e-400","from":"0.5."}"#, 99.0, 100, "a.99..1e-400"),
    ];
    for (raw, want_cur, want_next, want_ep) in accepted {
        let parsed = crate::persistdoc::parse_summon(raw).expect("valid summon document");
        assert_eq!(parsed.get("summon").and_then(Json::as_f64), Some(want_cur));
        assert_eq!(parsed.get("epoch").and_then(Json::as_str), Some(want_ep));
        fs::write(&summon.summon, raw).unwrap();
        assert_eq!(summon.ring().unwrap(), want_next);
        let next = crate::persistdoc::read_summon(&summon.summon).unwrap();
        assert_eq!(next.get("summon").and_then(Json::as_f64), Some(want_next as f64));
        assert_eq!(next.get("epoch").and_then(Json::as_str), Some(want_ep));
    }

    // Unrelated JSON parsing remains untouched by the summon-local underflow check.
    let generic = jsondoc::parse(r#"{"x":1e-400}"#).expect("generic jsondoc parse stays untouched");
    assert_eq!(generic.get("x").and_then(Json::as_f64), Some(0.0));
}

#[test]
fn summon_enforces_exact_depth_32_boundary_including_shadowed_fields() {
    let dir = TestDir::new("summon-r7-depth");
    let summon = Summon::at(dir.path());
    fs::create_dir_all(summon.summon.parent().unwrap()).unwrap();

    let arr31_0 = format!("{{\"summon\":99,\"epoch\":{}0{},\"epoch\":\"E1\"}}", "[".repeat(31), "]".repeat(31));
    let arr31_0_rev = format!("{{\"epoch\":{}0{},\"epoch\":\"E1\",\"summon\":99}}", "[".repeat(31), "]".repeat(31));
    let arr32_empty = format!("{{\"summon\":99,\"epoch\":{}{},\"epoch\":\"E1\"}}", "[".repeat(32), "]".repeat(32));
    let obj31_empty = format!("{{\"summon\":99,\"epoch\":{}{{}}{},\"epoch\":\"E1\"}}", "{\"a\":".repeat(31), "}".repeat(31));
    let obj30_val = format!("{{\"summon\":99,\"epoch\":{}{{\x22b\x22:0}}{},\"epoch\":\"E1\"}}", "{\"a\":".repeat(30), "}".repeat(30));

    for bad in [&arr31_0, &arr31_0_rev, &arr32_empty, &obj31_empty, &obj30_val] {
        assert!(crate::persistdoc::parse_summon(bad).is_err(), "parse_summon must reject {}", bad);
        fs::write(&summon.summon, bad).unwrap();
        assert!(summon.ring().unwrap_err().contains("left unchanged"), "ring must refuse {}", bad);
        assert_eq!(fs::read_to_string(&summon.summon).unwrap(), *bad);
    }

    let arr30_0 = format!("{{\"summon\":99,\"epoch\":{}0{},\"epoch\":\"E1\"}}", "[".repeat(30), "]".repeat(30));
    let arr30_0_rev = format!("{{\"epoch\":{}0{},\"epoch\":\"E1\",\"summon\":99}}", "[".repeat(30), "]".repeat(30));
    let arr31_empty = format!("{{\"summon\":99,\"epoch\":{}{},\"epoch\":\"E1\"}}", "[".repeat(31), "]".repeat(31));
    let arr31_ws = format!("{{\"summon\":99,\"epoch\":{} \n\t\r {},\"epoch\":\"E1\"}}", "[".repeat(31), "]".repeat(31));
    let obj30_empty = format!("{{\"summon\":99,\"epoch\":{}{{}}{},\"epoch\":\"E1\"}}", "{\"a\":".repeat(30), "}".repeat(30));
    let str_brackets = format!("{{\"summon\":99,\"epoch\":\"{}{}\",\"epoch\":\"E1\"}}", "[".repeat(40), "]".repeat(40));
    let dup_valid = "{\"summon\":1,\"summon\":99,\"epoch\":\"E0\",\"epoch\":\"E1\"}".to_string();

    for ok in [&arr30_0, &arr30_0_rev, &arr31_empty, &arr31_ws, &obj30_empty, &str_brackets, &dup_valid] {
        let parsed = crate::persistdoc::parse_summon(ok).expect("valid depth-31 summon document");
        assert_eq!(parsed.get("summon").and_then(Json::as_f64), Some(99.0));
        assert_eq!(parsed.get("epoch").and_then(Json::as_str), Some("E1"));
        fs::write(&summon.summon, ok).unwrap();
        assert_eq!(summon.ring().unwrap(), 100);
    }
}
