use super::{
    input::Key,
    model::Model,
    wire::{word, Wire},
};
use flea::{bytename::ExactText as _, keys};
use std::io;

pub fn edit(m: &mut Model, key: &Key, w: &mut Wire) -> io::Result<()> {
    let mut editor = m.editor.take().unwrap();
    let kind = editor.kind;
    if editor.pending {
        m.editor = Some(editor);
        return Ok(());
    }
    let mut unchanged = false;
    if matches!(kind, "search" | "filter") && key.mods == "ctrlshift" {
        let input = keys::Input {
            key: &key.name,
            text: &key.text,
            modifiers: keys::CONTROL | keys::SHIFT,
        };
        if keys::lookup(&m.preset, keys::Context::Listing, keys::Frontend::Tui, input).action()
            == "copyPath"
        {
            m.editor = Some(editor);
            return super::actions::act(m, "copyPath", w);
        }
    }
    if key.name == "Escape"
        || (m.preset == "yazi"
            && key.mods == "ctrl"
            && matches!(key.name.as_str(), "C" | "BracketLeft"))
    {
        if kind == "filter" {
            m.apply_filter(String::new(), w)?;
        }
        if kind == "jump" {
            super::fuzzy_jump::close(m);
        }
        if kind == "search"
            && let Some(active) = &m.find.active {
                m.find.mode = active.contents;
                m.find.session.scope = active.scope;
            }
        if kind == "path" {
            super::jump::close(m);
        }
        return Ok(());
    }
    // Down or Shift+Return on a typing Find or Filter line commits it without acting on a row, so its results can be read first.
    let browse = matches!(kind, "search" | "filter")
        && matches!(
            (key.name.as_str(), key.mods.as_str()),
            ("Down", "") | ("Return" | "Enter", "shift")
        );
    // Otherwise only a plain Return or keypad Enter commits; Shift, Ctrl or Alt with Return leaves the line as it is.
    if matches!(key.name.as_str(), "Return" | "Enter") && !key.mods.is_empty() && !browse {
        m.editor = Some(editor);
        return Ok(());
    }
    if key.name == "Return" || key.name == "Enter" || browse {
        if !editor.valid_localized(&m.i18n) {
            m.editor = Some(editor);
            return Ok(());
        }
        let value = &editor.value;
        match kind {
            "path" => {
                let target = match m.jump.chosen().map(|choice| choice.target.clone()) {
                    Some(target) => target,
                    None => m.jump.resolve(value, &editor.path),
                };
                super::jump::close(m);
                super::actions::navigate(m, target, w)?;
            }
            "findPrevious" => super::finder::query(m, value.clone(), true, w)?,
            "filter" => m.apply_filter(value.clone(), w)?,
            "search" => {
                if value.is_empty() {
                    return Ok(());
                }
                let started = super::contents::start(m, value.clone(), editor.path.clone(), w)?;
                if !started {
                    m.editor = Some(editor);
                    return Ok(());
                }
            }
            "rename" => {
                if editor.opening.as_deref() == Some(value.as_str()) {
                    return Ok(());
                }
                w.send(vec![
                    ("c", word("rename")),
                    ("path", word(&editor.path.exact_text())),
                    ("to", word(value)),
                ])?;
            }
            "mkdir" | "newfile" => {
                let default_base = editor
                    .default_base
                    .as_deref()
                    .filter(|base| kind == "mkdir" && *base == value.as_str());
                let mut fields = vec![
                    ("c", word(kind)),
                    ("op", word("newFile")),
                    ("id", super::wire::number(m.action_id)),
                    ("path", word(&editor.path.exact_text())),
                    (
                        "name",
                        word(if default_base.is_some() { "" } else { value }),
                    ),
                ];
                if let Some(base) = default_base {
                    fields.push(("defaultBase", word(base)));
                }
                w.send(fields)?;
            }
            _ => {}
        }
        if matches!(kind, "rename" | "mkdir" | "newfile") {
            editor.pending = true;
            m.editor = Some(editor);
        }
        return if browse {
            Ok(())
        } else {
            enter_once::arm(m, kind, w)
        };
    } else if key.name == "Tab" && kind == "path" {
        if let Some(path) = m.jump.take(&editor.path) {
            editor.replace(path);
        } else if !m.completion.is_empty() {
            editor.replace(m.completion.clone());
        }
    } else if kind == "path" && suggestion_step(key).is_some() {
        m.jump.step(suggestion_step(key).unwrap_or(0));
        m.editor = Some(editor);
        return Ok(());
    } else if kind == "jump"
        && let Some(delta) = suggestion_step(key)
    {
        m.editor = Some(editor);
        return super::fuzzy_jump::step(m, delta > 0, w);
    } else if key.name == "G" && key.mods == "ctrl" && kind == "search" {
        m.find.mode = !m.find.mode;
    } else if key.name == "Tab" && kind == "search" {
        // Tab skips a scope that would search this same folder again; with none left the scope stays.
        if let Some(scope) = super::prompts::tab_scope(&m.find.session, &editor.path) {
            m.find.session.scope = scope;
        }
    } else {
        let before = editor.value.clone();
        editor.update(key);
        unchanged = editor.value == before;
    }
    if kind == "filter" {
        m.apply_filter(editor.value.clone(), w)?;
    } else if kind == "findPrevious" {
        super::finder::query(m, editor.value.clone(), true, w)?;
    } else if kind == "jump" && !unchanged {
        super::fuzzy_jump::change(m, editor.value.clone(), w)?;
    }
    // A caret move leaves the line as it was, so its completion, its rows and the highlighted one all stand.
    if kind == "path" && !unchanged {
        m.jump.edited(&editor.value);
        let ghost = m.completer.request(&editor.value, &editor.path, m.jump.anchor());
        m.completion = ghost.clone();
        m.jump.refresh(&editor.value, &editor.path, &ghost, false);
    }
    m.editor = Some(editor);
    Ok(())
}

fn suggestion_step(key: &Key) -> Option<isize> {
    match (key.name.as_str(), key.mods.as_str()) {
        ("Down", "") | ("N", "ctrl") => Some(1),
        ("Up", "") | ("P", "ctrl") => Some(-1),
        _ => None,
    }
}

#[path = "enter_once.rs"]
pub(super) mod enter_once;

#[cfg(test)]
mod tests {
    use super::{Key, Wire};
    use crate::tui::{
        action_key_tests::{drain, listing},
        actions,
        keymap::Map,
        model::Model,
        wire::{self, text},
    };

    fn press(model: &mut Model, key: Key, map: &Map, wire: &mut Wire) {
        actions::key(model, &key, map, wire).unwrap();
    }

    #[test]
    fn search_and_filter_copy_path_while_the_query_is_typing() {
        let map = Map::load();
        for mode in ["search", "filter"] {
            let (mut wire, reader) = wire::echo_wire();
            let mut model = listing(&mut wire, "default");
            model.cursor = 1;
            actions::act(&mut model, mode, &mut wire).unwrap();
            press(&mut model, Key::character('f', ""), &map, &mut wire);
            if mode == "filter" {
                drain(&mut wire);
                let answer =
                    r#"{"t":"filtered","id":1,"query":"f","n":2,"rows":[1],"listing":1}"#;
                model
                    .receive(crate::jsondoc::parse(answer).unwrap(), &mut wire)
                    .unwrap();
            }
            drain(&mut wire);
            press(&mut model, Key::named("C", "ctrlshift"), &map, &mut wire);
            let lines = drain(&mut wire);
            let request = lines
                .iter()
                .find(|line| text(line, "c") == "paths")
                .expect("Copy path asks for the displayed row");
            let rows = request.get("rows").and_then(crate::jsondoc::Json::as_array);
            assert_eq!(rows, Some([wire::number(1)].as_slice()), "{mode}");
            assert_eq!(model.parity17.copy_text, Some("path"));
            let editor = model.editor.as_ref().unwrap();
            assert_eq!((editor.kind, editor.value.as_str()), (mode, "f"));
            wire::finish(wire, reader);
        }
    }

    #[test]
    fn yazi_query_copy_path_does_not_take_ctrl_c_cancel() {
        let (mut wire, reader) = wire::echo_wire();
        let mut model = listing(&mut wire, "yazi");
        let map = Map::load();
        actions::act(&mut model, "search", &mut wire).unwrap();
        press(&mut model, Key::named("C", "ctrl"), &map, &mut wire);
        assert!(model.editor.is_none());
        assert!(drain(&mut wire).is_empty());
        wire::finish(wire, reader);
    }
}
