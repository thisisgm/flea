use super::Row;
use crate::ui_logic_plugin_settings::{
    schema::{Kind, Value},
    wire::Plugin,
};

pub(super) fn schema_rows(plugin: &Plugin) -> Vec<Row> {
    let mut rows = Vec::new();
    for field in &plugin.manifest.schema {
        let value = plugin
            .settings
            .iter()
            .find(|(k, _)| *k == field.key)
            .map(|(_, v)| v.clone());
        let id = format!("{}:{}", plugin.manifest.id, field.key);
        let (label, available) = (field.label.clone(), plugin.enabled);
        rows.push(match (&field.kind, value) {
            (Kind::Boolean { .. }, Some(Value::Bool(on))) => Row::Check {
                id,
                label,
                glyph: String::new(),
                on,
                available,
            },
            (
                Kind::Integer {
                    min,
                    max,
                    step,
                    unit,
                    ..
                },
                Some(Value::Int(value)),
            ) => Row::Number {
                id,
                label,
                value,
                min: *min,
                max: *max,
                step: *step,
                unit: unit.clone(),
                available,
            },
            (Kind::Text { placeholder, .. }, Some(Value::Text(value))) => Row::Field {
                id,
                label,
                glyph: String::new(),
                value,
                placeholder: placeholder.clone(),
                available,
            },
            (
                Kind::Choice {
                    options, swatches, ..
                },
                Some(Value::Choice(selected)),
            ) => Row::Choice {
                id,
                label,
                glyph: String::new(),
                values: options.iter().map(|(v, _)| v.clone()).collect(),
                labels: options.iter().map(|(_, l)| l.clone()).collect(),
                swatches: swatches.clone(),
                selected,
                available,
            },
            // The listing always carries a clamped value of the field's own type, so this arm is a malformed listing.
            _ => continue,
        });
        if !field.hint.is_empty() {
            rows.push(Row::Hint {
                text: field.hint.clone(),
            });
        }
    }
    rows
}
