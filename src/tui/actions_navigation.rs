use super::*;
use crate::tui;

pub(in crate::tui) fn navigate(m: &mut Model, path: PathBuf, w: &mut Wire) -> io::Result<()> {
    if m.pending.is_some() {
        return Ok(());
    }
    m.navigation_before = Some((m.back.clone(), m.forward.clone(), m.tab));
    m.back.push(m.path.clone());
    m.forward.clear();
    m.open(path, w)
}
pub(super) fn history(m: &mut Model, forward: bool, w: &mut Wire) -> io::Result<()> {
    if m.pending.is_some() {
        return Ok(());
    }
    m.navigation_before = Some((m.back.clone(), m.forward.clone(), m.tab));
    let next = if forward {
        m.forward.pop()
    } else {
        m.back.pop()
    };
    if let Some(path) = next {
        if forward {
            m.back.push(m.path.clone());
        } else {
            m.forward.push(m.path.clone());
        }
        m.open(path, w)?;
    }
    Ok(())
}
// Both front ends cap the strip at nine, so a tenth tab is refused with the same words; the status line takes no final period.
pub(super) fn tab_full(m: &mut Model) -> bool {
    if m.tabs.len() >= crate::uischema::MAX_LAST_TABS {
        m.say_key("tui.actions.nine_tabs_is_the_most");
        return true;
    }
    false
}
// Both arms push a fresh tab on the given path and switch to it.
pub(super) fn push_tab(m: &mut Model, path: std::path::PathBuf, w: &mut Wire) -> io::Result<()> {
    m.tabs.push(Tab {
        path,
        cursor: 0,
        back: Vec::new(),
        forward: Vec::new(),
    });
    let index = m.tabs.len() - 1;
    tab(m, index, w)
}
// The folders the other tabs show, so the backend keeps their settled sizes across this listing.
pub(in crate::tui) fn other_tabs(m: &Model) -> Json {
    let paths = m.tabs.iter().enumerate().filter(|&(i, _)| i != m.tab);
    Json::Arr(paths.map(|(_, tab)| word(&tab.path.exact_text())).collect())
}
pub(super) fn tab(m: &mut Model, index: usize, w: &mut Wire) -> io::Result<()> {
    if m.pending.is_some() || index >= m.tabs.len() || index == m.tab {
        return Ok(());
    }
    tui::fuzzy_jump::close(m);
    m.filter.clear();
    if m.editor.as_ref().is_some_and(|editor| editor.kind == "filter") {
        m.editor = None;
    }
    m.navigation_before = Some((m.back.clone(), m.forward.clone(), m.tab));
    m.tabs[m.tab] = Tab {
        path: m.path.clone(),
        cursor: m.cursor,
        back: m.back.clone(),
        forward: m.forward.clone(),
    };
    m.tab = index;
    let next = m.tabs[index].clone();
    m.restore_cursor = Some(next.cursor);
    m.back = next.back;
    m.forward = next.forward;
    m.open(next.path, w)
}
