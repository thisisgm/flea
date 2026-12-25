use super::*;
use crate::jsondoc::{self, Json, MAX_DEPTH};

fn ref_string<'a>(value: &'a Json, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("{key} must be a string"))
}

fn ref_uint(value: &Json, key: &str) -> Result<usize, String> {
    match value.get(key) {
        Some(Json::Num(number)) => number
            .parse()
            .map_err(|_| format!("{key} must be an unsigned integer")),
        _ => Err(format!("{key} must be an unsigned integer")),
    }
}

fn ref_int(value: &Json, key: &str) -> Result<i64, String> {
    match value.get(key) {
        Some(Json::Num(number)) => number
            .parse()
            .map_err(|_| format!("{key} must be an integer")),
        _ => Err(format!("{key} must be an integer")),
    }
}

fn ref_num<T: std::str::FromStr>(value: &Json) -> Option<T> {
    match value {
        Json::Num(n) => n.parse().ok(),
        _ => None,
    }
}

type RefEnvelope = (
    Reply,
    Option<String>,
    Option<Result<usize, ()>>,
    bool,
    Option<usize>,
);

fn ref_parse_envelope(line: &str) -> Result<RefEnvelope, String> {
    let document = jsondoc::parse(line)?;
    let kind = ref_string(&document, "t")?.to_owned();
    let generation = document.get("gen").map(|v| match v {
        Json::Num(s) => s.parse::<usize>().map_err(|_| ()),
        _ => Err(()),
    });
    let writable = document.get("w").and_then(Json::as_bool) != Some(false);
    let changed = match document.get("changed") {
        Some(Json::Num(s)) => s.parse::<usize>().ok(),
        _ => None,
    };
    let (reply, other_kind) = match kind.as_str() {
        "listed" => (
            Reply::Listed {
                path: ref_string(&document, "path")?.to_owned(),
                total: ref_uint(&document, "n")?,
            },
            None,
        ),
        "rows" => {
            let rows = document
                .get("rows")
                .and_then(Json::as_array)
                .ok_or("rows must be an array")?;
            let kinds = document
                .get("kinds")
                .and_then(Json::as_array)
                .unwrap_or(&[]);
            let start = ref_uint(&document, "start")?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                let link = match row.get("l") {
                    None => None,
                    Some(_) => Some(ref_string(row, "l")?.to_owned()),
                };
                let real_modes = match row.get("x") {
                    None => true,
                    Some(v) => v.as_bool().ok_or("x must be a boolean")?,
                };
                out.push(RowFacts {
                    listing_index: None,
                    source: row.get("source").and_then(Json::as_str).map(str::to_owned),
                    depth: row
                        .get("depth")
                        .map(|_| ref_uint(row, "depth"))
                        .transpose()?
                        .unwrap_or(0),
                    open: row.get("open").and_then(Json::as_bool).unwrap_or(false),
                    tags: row
                        .get("tg")
                        .map(|v| {
                            v.as_array()
                                .ok_or_else(|| "tg must be an array".to_owned())?
                                .iter()
                                .map(|t| {
                                    t.as_str()
                                        .map(str::to_owned)
                                        .ok_or_else(|| "tg names must be strings".to_owned())
                                })
                                .collect::<Result<Vec<_>, _>>()
                        })
                        .transpose()?,
                    emblems: row
                        .get("em")
                        .map(|v| {
                            let items = v
                                .as_array()
                                .ok_or_else(|| "em must be an array".to_owned())?;
                            let mut pair = [None, None];
                            for item in items {
                                let word = item
                                    .as_str()
                                    .ok_or_else(|| "em must be strings".to_owned())?;
                                if let Some(emblem) =
                                    crate::ui_logic_plugin_settings::emblems::Emblem::from_word(
                                        word,
                                    )
                                {
                                    crate::ui_logic_plugin_settings::emblems::push_pair(
                                        &mut pair, emblem,
                                    );
                                }
                            }
                            Ok::<_, String>(pair)
                        })
                        .transpose()?
                        .unwrap_or([None, None]),
                    name: ref_string(row, "n")?.to_owned(),
                    rule_hidden: row.get("h").and_then(Json::as_bool).unwrap_or(false),
                    dir: row
                        .get("d")
                        .and_then(Json::as_bool)
                        .ok_or("d must be a boolean")?,
                    size: ref_uint(row, "s")? as u64,
                    mtime: ref_int(row, "m")?,
                    birth: match row.get("b") {
                        None | Some(Json::Null) => None,
                        Some(_) => {
                            Some(ref_int(row, "b").map_err(|_| "b must be an integer or null")?)
                        }
                    },
                    mode: u32::try_from(ref_uint(row, "p")?).map_err(|_| "p must fit a mode")?,
                    icon: ref_string(row, "i")?.to_owned(),
                    link,
                    real_modes,
                    thumbless: row.get("t").and_then(Json::as_bool) == Some(false),
                    kind: match row.get("k") {
                        Some(Json::Num(k)) => k.parse::<usize>().ok(),
                        _ => None,
                    }
                    .and_then(|k| kinds.get(k))
                    .and_then(Json::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                    inline: None,
                });
            }
            for pair in document.get("z").and_then(Json::as_array).unwrap_or(&[]) {
                let (r, b): (Option<usize>, Option<u64>) = match pair.as_array() {
                    Some([r, b]) => (ref_num(r), ref_num(b)),
                    _ => (None, None),
                };
                let (Some(r), Some(b)) = (r, b) else {
                    return Err("z must hold [row,bytes] pairs".into());
                };
                if let Some(facts) = r.checked_sub(start).and_then(|at| out.get_mut(at)) {
                    facts.inline = Some(b);
                }
            }
            (
                Reply::Rows {
                    start,
                    rows: out,
                    listing: ref_uint(&document, "listing")?,
                },
                None,
            )
        }
        "error" => (
            Reply::Error {
                operation: ref_string(&document, "where")?.to_owned(),
                path: ref_string(&document, "path")?.to_owned(),
                message: ref_string(&document, "msg")?.to_owned(),
                mode: match document.get("mode") {
                    None => 0,
                    Some(Json::Num(v)) => v.parse().map_err(|_| "mode must fit a mode")?,
                    _ => return Err("mode must be an unsigned integer".into()),
                },
            },
            None,
        ),
        _ => (Reply::Other, Some(kind)),
    };
    Ok((reply, other_kind, generation, writable, changed))
}

fn assert_parity(line: &str) {
    let expected = ref_parse_envelope(line);
    let actual = parse_reply_envelope(line).map(|env| {
        (
            env.reply,
            env.other_kind.map(std::borrow::Cow::into_owned),
            env.generation,
            env.writable,
            env.changed,
        )
    });
    match (expected, actual) {
        (Ok(exp), Ok(got)) => assert_eq!(got, exp, "mismatch on valid input: {line}"),
        (Err(_), Err(_)) => {}
        (exp, got) => {
            panic!("parity divergence on {line:?}\n  expected: {exp:?}\n  actual:   {got:?}")
        }
    }
}

#[test]
fn parity_covers_arbitrary_key_order_unknown_nested_values_and_other_replies() {
    for line in [
        r#"{"n":7,"path":"/srv/files","w":false,"gen":3,"changed":2,"t":"listed"}"#,
        r#"{"listing":9,"z":[[11,512],[9,1]],"kinds":["Doc",123,"Dir"],"rows":[{"i":"file","p":33188,"m":-100,"s":42,"d":false,"n":"x.txt","k":0,"source":"1:2:3","depth":2,"open":true,"h":true,"t":false,"x":false,"l":"../y","tg":["Red","Blue"],"extra":{"a":[1,"q\"w}[]",{"nested":true}]}},{"n":"d","d":true,"s":0,"m":0,"p":16877,"i":"folder","k":2,"extra":[null,false,1.5e-2]}],"start":10,"t":"rows","gen":4}"#,
        r#"{"mode":16832,"msg":"denied","path":"/root","where":"scan","extra":{"k":"[}\"]"},"t":"error"}"#,
        r#"{"t":"peeked","path":"/a","first":320,"n":1,"rows":[{"n":"only_name","d":false}]}"#,
        r#"{"t":"filtered","query":"abc","id":2,"n":3,"rows":[0,4,9]}"#,
        r#"{"t":"trashbrowse","id":1,"op":"list","rows":[{"uri":"x"}]}"#,
        r#"{"t":"thumbed","row":0,"file":"/cache/a.png","ms":1.25}"#,
        r#"  { "t" : "listed" , "path" : "/spaced" , "n" : 0 }  "#,
    ] {
        assert_parity(line);
    }
}

#[test]
fn parity_matches_duplicate_keys_last_wins_across_root_and_rows() {
    for line in [
        r#"{"t":"other","t":"listed","path":123,"path":"/ok","n":"bad","n":5,"w":false,"w":true,"gen":"bad","gen":9,"changed":"bad","changed":3}"#,
        r#"{"t":"listed","path":"/ok","n":5,"w":true,"w":false,"gen":9,"gen":"bad","changed":3,"changed":"bad"}"#,
        r#"{"t":"rows","rows":[1,2],"t":"other"}"#,
        r#"{"t":"rows","rows":"bad","rows":[{"n":1,"n":"ok","d":"no","d":false,"s":-1,"s":7,"m":"x","m":-5,"p":9999999999,"p":420,"i":0,"i":"ico","l":1,"l":"sym","x":1,"x":false,"depth":"x","depth":3,"open":true,"open":0,"h":true,"h":"no","t":false,"t":1,"source":"a","source":null,"k":0,"k":"no","tg":false,"tg":["One"]}],"start":"x","start":0,"listing":"x","listing":2,"kinds":null,"kinds":["Doc"],"z":[[0]],"z":[[0,88]]}"#,
        r#"{"t":"rows","rows":[{"n":"a","d":false,"s":0,"m":0,"p":0,"i":"f","tg":[1],"tg":[]}],"start":0,"listing":1,"z":[[0]],"z":null}"#,
        r#"{"t":"rows","rows":[{"n":"a","d":false,"s":0,"m":0,"p":0,"i":"f","tg":["Ok"],"tg":[1]}],"start":0,"listing":1}"#,
        r#"{"t":"error","where":"a","path":"/p","msg":"m","mode":"bad","mode":448}"#,
        r#"{"t":"error","where":"a","path":"/p","msg":"m","mode":448,"mode":"bad"}"#,
        r#"{"t":"listed","rows":[1],"t":"rows","start":0,"listing":1}"#,
        r#"{"t":"listed","rows":[{"n":"a","d":false,"s":0,"m":0,"p":0,"i":"f"}],"t":"rows","start":0,"listing":1}"#,
    ] {
        assert_parity(line);
    }
}

#[test]
fn parity_handles_unicode_escapes_surrogates_and_escaped_keys() {
    for line in [
        r#"{"\u0074":"listed","\u0070ath":"/srv/\ud83d\udcc1/caf\u00e9","\u006e":1,"\u0077":false,"\u0067en":5,"changed":1}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"\ud83d\udcc1 \ud83d \udcc1 \ud83d\u0041 \"\\\/\b\f\n\r\t","d":false,"s":0,"m":0,"p":0,"i":"text-\u0070lain","k":0}],"kinds":["\u0046ile \ud83d\udcc4"]}"#,
        r#"{"t":"error","where":"w","path":"/x/\ud83d","msg":"\udcc1"}"#,
    ] {
        assert_parity(line);
    }
}

#[test]
fn parity_covers_number_boundaries_and_invalid_json() {
    for line in [
        r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a","d":false,"s":0,"m":-0,"p":0,"i":"f"}]}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a","d":false,"s":-0,"m":0,"p":0,"i":"f"}]}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a","d":false,"s":18446744073709551615,"m":-9223372036854775808,"p":4294967295,"i":"f"}]}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a","d":false,"s":18446744073709551616,"m":0,"p":0,"i":"f"}]}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a","d":false,"s":0,"m":-9223372036854775809,"p":0,"i":"f"}]}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[{"n":"a","d":false,"s":0,"m":9223372036854775807,"p":4294967296,"i":"f"}]}"#,
        r#"{"t":"listed","path":"/p","n":1,"f":1e308}"#,
        r#"{"t":"listed","path":"/p","n":1,"f":1e400}"#,
        r#"{"t":"listed","path":"/p","n":01}"#,
        r#"{"t":"listed","path":"/p","n":1.}"#,
        r#"{"t":"listed","path":"/p","n":.5}"#,
        r#"{"t":"listed","path":"/p","n":+1}"#,
        r#"{"t":"listed","path":"/p","n":1.2.3}"#,
        r#"{"t":"listed","path":"/p","n":1e}"#,
        r#"{"t":"listed","path":"/p","n":1} trailing"#,
        r#"{"t":"listed","path":"/p\q","n":1}"#,
        r#"{"t":"listed","path":"/p\u12","n":1}"#,
        r#"{"t":"listed","path":"/p\u+041","n":1}"#,
        "{\"t\":\"listed\",\"path\":\"/p\x01\",\"n\":1}",
        r#"{"t":"listed","path":"/p","n":1"#,
        r#"{"t":"other","bad":1e400}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[],"z":[[0,1,2]]}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[],"z":[[]]}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[],"z":[[-1,0]]}"#,
        r#"{"t":"rows","start":0,"listing":1,"rows":[],"z":[[0,-1]]}"#,
        r#"[]"#,
        r#"123"#,
        r#""str""#,
        r#"null"#,
        r#"true"#,
        r#"{}"#,
        r#""#,
    ] {
        assert_parity(line);
    }
}

#[test]
fn parity_enforces_the_exact_depth_limit_for_unknown_values() {
    let nested = |arrays| format!("{}{}", "[".repeat(arrays), "]".repeat(arrays));
    let root = |depth| {
        let value = nested(depth);
        format!(r#"{{"t":"listed","path":"/p","n":1,"x":{value}}}"#)
    };
    let row = |depth| {
        // The root object, rows array and row object have depths 0, 1 and 2.
        let value = nested(depth - 2);
        format!(
            r#"{{"t":"rows","start":0,"listing":1,"rows":[{{"n":"a","d":false,"s":0,"m":0,"p":0,"i":"f","u":{value}}}]}}"#
        )
    };
    let deep_ok = root(MAX_DEPTH - 1);
    let deep_bad = root(MAX_DEPTH);
    let row_deep_ok = row(MAX_DEPTH - 1);
    let row_deep_bad = row(MAX_DEPTH);
    for (line, accepted) in [
        (deep_ok, true),
        (deep_bad, false),
        (row_deep_ok, true),
        (row_deep_bad, false),
    ] {
        assert_parity(&line);
        assert_eq!(parse_reply_envelope(&line).is_ok(), accepted, "{line}");
    }
}

#[test]
fn parity_matches_on_realistic_350_row_reply() {
    let mut line = String::from(r#"{"t":"rows","start":0,"rows":["#);
    for i in 0..350usize {
        if i > 0 {
            line.push(',');
        }
        let dir = i % 10 == 0;
        let icon = if dir { "folder" } else { "text-plain" };
        let k = usize::from(!dir);
        let extra = if i % 25 == 0 {
            r#","tg":["Red","Work"]"#
        } else if i % 17 == 0 {
            r#","l":"../target\"link""#
        } else if i % 31 == 0 {
            r#","x":false,"h":true"#
        } else {
            ""
        };
        line.push_str(&format!(
            r#"{{"n":"entry_{i:04}_caf\u00e9_\ud83d\udcc1.txt","d":{dir},"s":{},"m":{},"b":1700000000,"p":{},"i":"{icon}","t":{},"k":{k},"source":"2049:{}:32768"{extra}}}"#,
            i * 1024,
            1700000000i64 - (i as i64),
            if dir { 16877 } else { 33188 },
            !dir,
            10000 + i
        ));
    }
    line.push_str(r#"],"kinds":["Folder","Plain text document"],"ms":0.842,"listing":7,"z":[[0,4096],[10,8192]]}"#);
    assert_parity(&line);
}
