use super::{Env, Invalid, Json, Reply, request_with_progress};
use flea::ui_logic_plugin_settings::wire;

pub(in crate::backend) fn reply_stream(env: &Env, request: &Json, progress: &mut dyn FnMut(String)) -> String {
    let plugin = request.get("plugin").and_then(Json::as_str).unwrap_or("");
    let result = request_with_progress(
        env,
        plugin,
        request.get("request").unwrap_or(&Json::Null),
        &mut |message| {
            progress(wire::compact(&Json::Obj(vec![
                ("t".into(), Json::Str("pluginprogress".into())),
                (
                    "id".into(),
                    request.get("id").cloned().unwrap_or(Json::Num("0".into())),
                ),
                ("plugin".into(), Json::Str(plugin.into())),
                ("message".into(), message),
            ])));
        },
    );
    reply_line(request, result)
}

pub(in crate::backend) fn refusal(request: &Json, error: Invalid) -> String {
    reply_line(request, Err(error))
}

fn reply_line(request: &Json, result: Result<Reply, Invalid>) -> String {
    let plugin = request.get("plugin").and_then(Json::as_str).unwrap_or("");
    let (ok, message, progress, code, error) = match result {
        Ok(reply) => {
            let error = reply.message.get("op").and_then(Json::as_str) == Some("error");
            let detail = if error {
                reply
                    .message
                    .get("message")
                    .and_then(Json::as_str)
                    .unwrap_or("")
                    .to_owned()
            } else {
                String::new()
            };
            (
                !error,
                reply.message,
                Json::Arr(reply.progress),
                if error {
                    "operation".into()
                } else {
                    String::new()
                },
                detail,
            )
        }
        Err(error) => (
            false,
            Json::Null,
            Json::Arr(Vec::new()),
            error.code.to_owned(),
            error.detail,
        ),
    };
    wire::compact(&Json::Obj(vec![
        ("t".into(), Json::Str("pluginruntime".into())),
        (
            "id".into(),
            request.get("id").cloned().unwrap_or(Json::Num("0".into())),
        ),
        ("plugin".into(), Json::Str(plugin.into())),
        ("ok".into(), Json::Bool(ok)),
        ("message".into(), message),
        ("progress".into(), progress),
        ("code".into(), Json::Str(code)),
        ("error".into(), Json::Str(error)),
    ]))
}
