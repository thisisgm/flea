use super::{Book, Step};

// A window's starting book: nothing of its own saved, and no writer running.
pub fn book() -> Book {
    Book::default()
}

// A change asks for a write. A patch equal to the newest one already sent starts nothing.
pub fn asked(b: &Book, patch: &str) -> Step {
    let newest = if !b.pending.is_empty() {
        &b.pending
    } else if !b.inflight.is_empty() {
        &b.inflight
    } else {
        &b.saved
    };
    if patch == newest {
        return Step {
            book: b.clone(),
            start: String::new(),
            failed: false,
        };
    }
    if !b.inflight.is_empty() {
        let book = Book {
            saved: b.saved.clone(),
            inflight: b.inflight.clone(),
            pending: patch.to_string(),
        };
        return Step {
            book,
            start: String::new(),
            failed: false,
        };
    }
    let book = Book {
        saved: b.saved.clone(),
        inflight: patch.to_string(),
        pending: String::new(),
    };
    Step {
        book,
        start: patch.to_string(),
        failed: false,
    }
}

// The writer exited. Only a zero status proves the patch reached the file, and `owed` is what the window owes now.
pub fn exited(b: &Book, code: i64, owed: &str) -> Step {
    let next = if !b.pending.is_empty() && owed != "{}" {
        owed.to_string()
    } else {
        String::new()
    };
    let saved = if code == 0 {
        b.inflight.clone()
    } else {
        b.saved.clone()
    };
    Step {
        book: Book {
            saved,
            inflight: next.clone(),
            pending: String::new(),
        },
        start: next,
        failed: code != 0,
    }
}
