use super::{request_with_progress, Env, Invalid, Json, Reply};
use flea::ui_logic_plugin_settings::{manifest::Manifest, wire};
use std::sync::{Arc, LazyLock, Mutex};

type EventSink = Arc<dyn Fn(&str, Json) + Send + Sync>;
static EVENT_SINK: LazyLock<Mutex<Option<EventSink>>> = LazyLock::new(Mutex::default);

pub(in crate::backend) fn set_event_sink(sink: Option<EventSink>) {
    *EVENT_SINK.lock().unwrap_or_else(|p| p.into_inner()) = sink;
}

pub(super) fn emit_event(plugin_id: &str, message: Json) {
    if let Some(sink) = EVENT_SINK.lock().unwrap_or_else(|p| p.into_inner()).clone() {
        sink(plugin_id, message);
    }
}

pub(super) fn event_sink_for(manifest: &Manifest) -> Option<flea::plugin_runtime::EventSink> {
    manifest.block("emblems")?;
    let plugin_id = manifest.id.clone();
    Some(Arc::new(move |message: Json| emit_event(&plugin_id, message)))
}

pub(in crate::backend) fn reply_stream(
    env: &Env,
    request: &Json,
    progress: &mut dyn FnMut(String),
) -> String {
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

/// Filter out `network` and `phone` mount paths from an `emblems` request batch so slow or dead
/// remote mounts are never sent to sync emblem plugins. Returns `None` when every path in the
/// batch was remote (caller answers with an empty emblems map without starting the plugin).
pub(super) fn filter_emblem_request(message: &Json) -> Option<Json> {
    if message.get("op").and_then(Json::as_str) != Some("emblems") {
        return Some(message.clone());
    }
    let items = message.get("paths").and_then(Json::as_array)?;
    let table = crate::backend::iomount::mount_table()
        .unwrap_or_else(|_| crate::backend::mountinfo::MountTable::empty());
    let mut dir_remote: std::collections::HashMap<&std::path::Path, bool> =
        std::collections::HashMap::new();
    let mut kept = Vec::with_capacity(items.len());
    for item in items {
        let Some(path_str) = item.as_str() else {
            continue;
        };
        let path = std::path::Path::new(path_str);
        let parent = path.parent().unwrap_or_else(|| std::path::Path::new("/"));
        let parent_remote = *dir_remote
            .entry(parent)
            .or_insert_with(|| is_remote_mount(parent, &table));
        if parent_remote || is_remote_spelled(path, &table) {
            continue;
        }
        kept.push(Json::Str(path_str.to_owned()));
    }
    if kept.is_empty() {
        return None;
    }
    if kept.len() == items.len() {
        return Some(message.clone());
    }
    Some(Json::Obj(vec![
        ("op".into(), Json::Str("emblems".into())),
        ("paths".into(), Json::Arr(kept)),
    ]))
}

fn is_remote_spelled(
    path: &std::path::Path,
    table: &crate::backend::mountinfo::MountTable,
) -> bool {
    crate::backend::extclass::early_class_in(path, table)
        .is_some_and(|class| matches!(class, "network" | "phone"))
}

fn is_remote_mount(
    path: &std::path::Path,
    table: &crate::backend::mountinfo::MountTable,
) -> bool {
    if is_remote_spelled(path, table) {
        return true;
    }
    let owned = crate::backend::extclass::resolved_in_table(path, table);
    matches!(
        crate::backend::extclass::resolved_class_in(&owned, table),
        "network" | "phone"
    )
}

#[cfg(test)]
mod emblem_mount_filter_tests {
    use super::*;
    use flea::jsondoc::parse;

    #[test]
    fn filter_emblem_request_skips_network_and_phone_mounts_only() {
        let _guard = crate::backend::iomount::test_hold_body(
            "1 0 8:1 / / rw - ext4 /dev/sda1 rw\n2 1 0:42 / /mnt/nas rw - nfs4 nas:/share rw\n"
                .into(),
        );
        let req = parse(
            r#"{"op":"emblems","paths":["/mnt/nas/doc.txt","/run/user/1000/gvfs/mtp:host=phone/a.jpg","/home/me/local.txt"]}"#,
        )
        .unwrap();
        let filtered = filter_emblem_request(&req).expect("local path remains");
        let paths = filtered.get("paths").and_then(Json::as_array).unwrap();
        assert_eq!(paths, &[Json::Str("/home/me/local.txt".into())]);

        let all_remote =
            parse(r#"{"op":"emblems","paths":["/mnt/nas/a.txt","/mnt/nas/b.txt"]}"#).unwrap();
        assert!(filter_emblem_request(&all_remote).is_none());
    }
}
