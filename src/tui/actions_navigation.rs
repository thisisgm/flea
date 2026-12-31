use super::*;

pub(in crate::tui) fn navigate(m: &mut Model, path: PathBuf, w: &mut Wire) -> io::Result<()> {
    if m.pending.is_some() {
        return Ok(());
    }
    m.navigation_before = Some(super::NavigationBefore {
        back: m.back.clone(),
        forward: m.forward.clone(),
        tab: m.tab,
        tabs: None,
        tab_change: false,
    });
    m.back.push(m.path.clone());
    m.forward.clear();
    m.open(path, w)
}
pub(super) fn history(m: &mut Model, forward: bool, w: &mut Wire) -> io::Result<()> {
    if m.pending.is_some() {
        return Ok(());
    }
    let stack = if forward { &m.forward } else { &m.back };
    if stack.is_empty() {
        return Ok(());
    }
    m.navigation_before = Some(super::NavigationBefore {
        back: m.back.clone(),
        forward: m.forward.clone(),
        tab: m.tab,
        tabs: None,
        tab_change: false,
    });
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
    let tabs = m.tabs.clone();
    m.tabs.push(Tab {
        path,
        cursor: 0,
        back: Vec::new(),
        forward: Vec::new(),
    });
    let index = m.tabs.len() - 1;
    tab_with_rollback(m, index, Some(tabs), w)
}
// The folders the other tabs show, so the backend keeps their settled sizes across this listing.
pub(in crate::tui) fn other_tabs(m: &Model) -> Json {
    let paths = m.tabs.iter().enumerate().filter(|&(i, _)| i != m.tab);
    Json::Arr(paths.map(|(_, tab)| word(&tab.path.exact_text())).collect())
}
pub(super) fn tab(m: &mut Model, index: usize, w: &mut Wire) -> io::Result<()> {
    tab_with_rollback(m, index, None, w)
}
fn tab_with_rollback(
    m: &mut Model,
    index: usize,
    tabs: Option<Vec<Tab>>,
    w: &mut Wire,
) -> io::Result<()> {
    if m.pending.is_some() || index >= m.tabs.len() || index == m.tab {
        return Ok(());
    }
    m.navigation_before = Some(super::NavigationBefore {
        back: m.back.clone(),
        forward: m.forward.clone(),
        tab: m.tab,
        tabs: tabs.or_else(|| Some(m.tabs.clone())),
        tab_change: true,
    });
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
