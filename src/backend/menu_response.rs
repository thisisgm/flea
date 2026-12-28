use crate::backend::menu_registry;
use crate::json::{escape, field_str, field_usize};

// One application row, the shape ui/js/Menu.js and ui/OpenWithDialog.qml both read.
pub(in crate::backend) fn application_entries(apps: &[menu_registry::Application]) -> String {
    apps.iter().map(|a| format!(r#"{{"id":"{}","label":"{}","icon":"{}","default":{}}}"#,
        escape(&a.id), escape(&a.label), escape(&a.icon), a.default))
        .collect::<Vec<String>>().join(",")
}

pub(crate) fn response(line: &str, result: Result<String, String>) -> String {
    let header = format!(r#""t":"menuaction","id":{},"op":"{}""#,
        field_usize(line, "id").unwrap_or(0), escape(&field_str(line, "op").unwrap_or_default()));
    match result {
        Ok(fields) => format!("{{{},\"ok\":true{}{}}}", header, if fields.is_empty() { "" } else { "," }, fields),
        Err(error) => format!(r#"{{{},"ok":false,"error":"{}"}}"#, header, escape(&error)),
    }
}
