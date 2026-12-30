// Painting the Go to folder suggestions over the foot of the body, under a rule that ends the pane dividers.
use super::Source;
use crate::i18n::I18n;
use crate::tui::{
    cells::{fit, text_width},
    layout,
    model::Model,
    theme::Theme,
};

const MAX_VISIBLE_ROWS: usize = 8;
// A narrower terminal keeps every cell for the path and names no source.
const SOURCE_MIN_COLUMNS: usize = 60;
const SOURCE_GAP: usize = 2;

// Returns how many bottom body rows the suggestion list (plus its rule) overwrote.
pub fn draw(m: &Model, theme: &Theme, columns: usize, lines: usize, rows: &mut [String]) -> usize {
    if columns < 2
        || !m
            .editor
            .as_ref()
            .is_some_and(|editor| editor.kind == "path")
    {
        return 0;
    }
    let count = m.jump.suggestions.len();
    let body = layout::body_height(lines);
    if count == 0 || body == 0 {
        return 0;
    }
    // The rule and the rows share half the body, with one row at least; a body of one row has no room for the rule.
    let visible = count
        .min(MAX_VISIBLE_ROWS)
        .min((body / 2).saturating_sub(1).max(1));
    let first = lines - 1 - visible;
    let base = theme.base();
    let has_rule = body > visible;
    if has_rule {
        let rule = layout::rule_for(m, columns, true, theme);
        rows[first - 2] = format!("\x1b[{};1H{base}{rule}", first - 1);
    }
    let start = match m.jump.cursor {
        Some(at) if at >= visible => (at + 1 - visible).min(count - visible),
        _ => 0,
    };
    for (offset, suggestion) in m
        .jump
        .suggestions
        .iter()
        .enumerate()
        .skip(start)
        .take(visible)
    {
        let term = first + offset - start;
        let selected = m.jump.cursor == Some(offset);
        let source = source_label(suggestion.source, &m.i18n);
        let row = row(&suggestion.display, &source, selected, columns, theme);
        rows[term - 1] = format!("\x1b[{term};1H{row}{base}");
    }
    visible + usize::from(has_rule)
}

// One row of exactly columns cells: the edge, the path with its folder's own name kept whole, the source when it fits, one blank.
fn row(path: &str, source: &str, selected: bool, columns: usize, theme: &Theme) -> String {
    let reset = if selected {
        let attribute = theme.depth.row_attribute(true, false);
        format!("\x1b[0m{}{}{attribute}", theme.cursor, theme.foreground)
    } else {
        theme.base()
    };
    let edge = if selected && !theme.depth.reverses() {
        format!("{}▎", theme.accent)
    } else {
        " ".to_owned()
    };
    // Muted ink is too faint on the cursor fill and at 16 colors, so there the folder's own name is bold instead.
    // The metadata ink would not do for the parent: on a light theme it is darker than the foreground.
    let bold = format!("{}\x1b[1m", theme.foreground);
    let (parent, leaf) = if selected || theme.depth.reverses() {
        (&theme.foreground, &bold)
    } else {
        (&theme.muted, &theme.foreground)
    };
    let room = columns - 2;
    let source_width = text_width(source);
    let named =
        columns >= SOURCE_MIN_COLUMNS && text_width(path) + SOURCE_GAP + source_width <= room;
    let path_width = if named {
        room - SOURCE_GAP - source_width
    } else {
        room
    };
    let path = layout::path_cells(path, path_width, parent, leaf);
    let source = if named {
        let ink = if selected {
            &theme.foreground
        } else {
            &theme.muted
        };
        format!(
            "{}{ink}{}",
            " ".repeat(SOURCE_GAP),
            fit(source, source_width)
        )
    } else {
        String::new()
    };
    format!("{reset}{edge}{path}{reset}{source} ")
}

fn source_label(source: Source, i18n: &I18n) -> String {
    match source {
        Source::Local => i18n.tr("settings.choice.local").to_lowercase(),
        Source::Places => i18n.tr("places.heading.places").to_lowercase(),
        Source::Zoxide => "zoxide".to_owned(),
        Source::Recent => i18n.tr("places.row.recent").to_lowercase(),
    }
}
