//! Scope roots are shared by the query protocol and its label.
use super::{Scope, Session};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HomeScope {
    #[default]
    WithinHome,
    AnyFolder,
}

impl Session {
    // The root a scope walks; Everywhere has no single root and no open shape at this base.
    pub fn scope_root(path: &str, home: &str, scope: Scope) -> Option<String> {
        let inside = !home.is_empty()
            && (path == home
                || path
                    .strip_prefix(home)
                    .is_some_and(|rest| rest.starts_with('/')));
        match scope {
            Scope::Folder => Some(path.to_owned()),
            Scope::Home if inside => Some(home.to_owned()),
            Scope::Home => Some(path.to_owned()),
            Scope::Everywhere => None,
        }
    }

    pub fn root(&self, path: &str, home: &str) -> Option<String> {
        if self.home_scope == HomeScope::AnyFolder && self.scope == Scope::Home && !home.is_empty()
        {
            return Some(home.to_owned());
        }
        Self::scope_root(path, home, self.scope)
    }

    // Tab's order: this folder, Home, everywhere, and everywhere only once its producer is wired.
    pub fn next_scope(&self) -> Scope {
        match self.scope {
            Scope::Folder => Scope::Home,
            Scope::Home if self.wire.everywhere => Scope::Everywhere,
            Scope::Home | Scope::Everywhere => Scope::Folder,
        }
    }
}
