// Pure-std persistent AVL map sharing unchanged subtrees and Arc<OsString> keys across CoW mutations.
use std::cmp::Ordering;
use std::ffi::{OsStr, OsString};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct MapNode<V> {
    pub(super) key: Arc<OsString>,
    pub(super) val: V,
    height: u8,
    pub(super) left: PersistentMap<V>,
    pub(super) right: PersistentMap<V>,
}

#[derive(Clone)]
pub(super) struct PersistentMap<V>(Option<Arc<MapNode<V>>>);

impl<V> Default for PersistentMap<V> {
    fn default() -> Self {
        Self(None)
    }
}

impl<V> PersistentMap<V> {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_none()
    }
    pub(super) fn contains_key(&self, key: &OsStr) -> bool {
        self.get(key).is_some()
    }
    #[cfg(test)]
    pub(super) fn root_arc(&self) -> Option<&Arc<MapNode<V>>> {
        self.0.as_ref()
    }
    pub(super) fn get(&self, key: &OsStr) -> Option<&V> {
        let mut cur = self.0.as_deref();
        while let Some(node) = cur {
            match key.cmp(node.key.as_os_str()) {
                Ordering::Less => cur = node.left.0.as_deref(),
                Ordering::Greater => cur = node.right.0.as_deref(),
                Ordering::Equal => return Some(&node.val),
            }
        }
        None
    }
}

impl<V: Clone> MapNode<V> {
    fn with(&self, left: PersistentMap<V>, right: PersistentMap<V>) -> PersistentMap<V> {
        PersistentMap::make(Arc::clone(&self.key), self.val.clone(), left, right)
    }
    fn balanced(&self, left: PersistentMap<V>, right: PersistentMap<V>) -> PersistentMap<V> {
        PersistentMap::balance(Arc::clone(&self.key), self.val.clone(), left, right)
    }
}

impl<V: Clone> PersistentMap<V> {
    fn h(&self) -> i32 {
        self.0.as_ref().map_or(0, |n| i32::from(n.height))
    }

    fn make(key: Arc<OsString>, val: V, left: Self, right: Self) -> Self {
        let height = 1 + left.h().max(right.h()) as u8;
        Self(Some(Arc::new(MapNode {
            key,
            val,
            height,
            left,
            right,
        })))
    }

    fn balance(key: Arc<OsString>, val: V, left: Self, right: Self) -> Self {
        let bf = left.h() - right.h();
        if bf > 1
            && let Some(l) = left.0.as_deref()
        {
            if l.left.h() < l.right.h()
                && let Some(lr) = l.right.0.as_deref()
            {
                let nl = l.with(l.left.clone(), lr.left.clone());
                let nr = Self::make(key, val, lr.right.clone(), right);
                return lr.with(nl, nr);
            }
            return l.with(l.left.clone(), Self::make(key, val, l.right.clone(), right));
        }
        if bf < -1
            && let Some(r) = right.0.as_deref()
        {
            if r.right.h() < r.left.h()
                && let Some(rl) = r.left.0.as_deref()
            {
                let nl = Self::make(key, val, left, rl.left.clone());
                let nr = r.with(rl.right.clone(), r.right.clone());
                return rl.with(nl, nr);
            }
            return r.with(Self::make(key, val, left, r.left.clone()), r.right.clone());
        }
        Self::make(key, val, left, right)
    }

    // Inserts or replaces `key` in O(log K), sharing unchanged subtrees and sibling Arc<OsString> keys.
    pub(super) fn insert(&mut self, key: &OsStr, val: V) -> Option<V> {
        let (next, old) = self.inserted(key, val);
        *self = next;
        old
    }

    fn inserted(&self, key: &OsStr, val: V) -> (Self, Option<V>) {
        let Some(n) = self.0.as_deref() else {
            let key = Arc::new(key.to_os_string());
            return (Self::make(key, val, Self(None), Self(None)), None);
        };
        match key.cmp(n.key.as_os_str()) {
            Ordering::Less => {
                let (left, old) = n.left.inserted(key, val);
                (n.balanced(left, n.right.clone()), old)
            }
            Ordering::Greater => {
                let (right, old) = n.right.inserted(key, val);
                (n.balanced(n.left.clone(), right), old)
            }
            Ordering::Equal => (
                Self::make(Arc::clone(&n.key), val, n.left.clone(), n.right.clone()),
                Some(n.val.clone()),
            ),
        }
    }

    // Removes `key` in O(log K), sharing unchanged subtrees and sibling Arc<OsString> keys.
    pub(super) fn remove(&mut self, key: &OsStr) -> Option<V> {
        let (next, old) = self.removed(key);
        if old.is_some() {
            *self = next;
        }
        old
    }

    fn remove_min(&self) -> Option<(Arc<OsString>, V, Self)> {
        let n = self.0.as_deref()?;
        if n.left.is_empty() {
            return Some((Arc::clone(&n.key), n.val.clone(), n.right.clone()));
        }
        let (mk, mv, nl) = n.left.remove_min()?;
        Some((mk, mv, n.balanced(nl, n.right.clone())))
    }

    fn removed(&self, key: &OsStr) -> (Self, Option<V>) {
        let Some(n) = self.0.as_deref() else {
            return (Self::default(), None);
        };
        match key.cmp(n.key.as_os_str()) {
            Ordering::Less => {
                let (l, old) = n.left.removed(key);
                let next = old
                    .as_ref()
                    .map_or_else(|| self.clone(), |_| n.balanced(l, n.right.clone()));
                (next, old)
            }
            Ordering::Greater => {
                let (r, old) = n.right.removed(key);
                let next = old
                    .as_ref()
                    .map_or_else(|| self.clone(), |_| n.balanced(n.left.clone(), r));
                (next, old)
            }
            Ordering::Equal => {
                let old = Some(n.val.clone());
                if n.left.is_empty() {
                    return (n.right.clone(), old);
                }
                match n.right.remove_min() {
                    Some((mk, mv, nr)) => (Self::balance(mk, mv, n.left.clone(), nr), old),
                    None => (n.left.clone(), old),
                }
            }
        }
    }
}
