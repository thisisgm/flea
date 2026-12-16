use super::{initialized, parse, Json, Options};

#[test]
fn tool_catalog_reports_exact_schemas_and_mcp_hints() {
    let replies = initialized(
        b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/list\"}\n",
        Options::default(),
    );
    let tools = replies[0]
        .get("result")
        .unwrap()
        .get("tools")
        .unwrap()
        .as_array()
        .unwrap();

    let pid = r#"{"type":"integer","minimum":1,"maximum":2147483647}"#;
    let count = r#"{"type":"integer","minimum":0,"maximum":18446744073709551615}"#;
    let positive = r#"{"type":"integer","minimum":1,"maximum":18446744073709551615}"#;
    let text = r#"{"type":"string"}"#;
    let nonempty = r#"{"type":"string","minLength":1}"#;
    let boolean = r#"{"type":"boolean"}"#;
    let text_list = r#"{"type":"array","items":{"type":"string"}}"#;
    let predicates = [
        ("revision_gt", count),
        ("presented_frame_gt", count),
        ("settled", boolean),
        ("idle", boolean),
        ("listing_settled", boolean),
        ("surface_open", nonempty),
        ("surface_closed", nonempty),
        ("path_eq", text),
    ];
    let mut wait_fields = vec![("pid", pid), ("timeout_ms", count)];
    wait_fields.extend(predicates);
    let any_of = Json::Arr(
        predicates
            .iter()
            .map(|(name, _)| parse(&format!(r#"{{"required":["{name}"]}}"#)))
            .collect(),
    );
    let diff_exclusion = parse(r#"{"required":["since_revision","include_closed"]}"#);

    let expected = [
        ("flea_windows", &[][..]),
        ("flea_capabilities", &[("pid", pid)][..]),
        (
            "flea_snapshot",
            &[
                ("pid", pid),
                ("surfaces", text_list),
                ("include_closed", boolean),
                ("row_limit", count),
                ("since_revision", count),
            ][..],
        ),
        (
            "flea_query",
            &[
                ("pid", pid),
                ("surface", nonempty),
                ("within", nonempty),
                ("text", text),
                ("from", count),
                ("limit", positive),
            ][..],
        ),
        ("flea_wait", &wait_fields),
        ("flea_act", &[][..]),
    ];
    assert_eq!(tools.len(), expected.len());
    for (tool, (name, fields)) in tools.iter().zip(expected) {
        assert_eq!(tool.get("name").and_then(Json::as_str), Some(name));
        let schema = tool.get("inputSchema").unwrap();
        let mut expected_keys = vec!["additionalProperties", "properties", "type"];
        match name {
            "flea_snapshot" => expected_keys.insert(1, "not"),
            "flea_wait" => expected_keys.insert(1, "anyOf"),
            _ => {}
        }
        let mut keys = schema
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>();
        keys.sort_unstable();
        assert_eq!(keys, expected_keys, "{name}");
        assert_eq!(schema.get("required"), None, "{name}");
        assert_eq!(schema.get("type").and_then(Json::as_str), Some("object"));
        assert_eq!(schema.get("additionalProperties"), Some(&Json::Bool(false)));
        let props = schema.get("properties").unwrap().as_object().unwrap();
        let expected_props = fields
            .iter()
            .map(|(name, schema)| ((*name).to_owned(), parse(schema)))
            .collect::<Vec<_>>();
        assert_eq!(props, &expected_props, "{name}");
        assert_eq!(
            schema.get("anyOf"),
            (name == "flea_wait").then_some(&any_of)
        );
        assert_eq!(
            schema.get("not"),
            (name == "flea_snapshot").then_some(&diff_exclusion)
        );

        let hints = tool.get("annotations").unwrap();
        let action = name == "flea_act";
        for (key, expected) in [
            ("readOnlyHint", !action),
            ("destructiveHint", action),
            ("idempotentHint", !action),
            ("openWorldHint", false),
        ] {
            assert_eq!(hints.get(key), Some(&Json::Bool(expected)));
        }
    }
}
