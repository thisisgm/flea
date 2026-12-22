//! The window's cells and their pixels, asked of the terminal once a change instead of twice a frame.
use super::terminal;
use std::sync::atomic::{AtomicBool, Ordering};

const SIGWINCH: i32 = 28;
static CHANGED: AtomicBool = AtomicBool::new(false);

// SAFETY: these are the libc signatures in signal(2).
unsafe extern "C" {
    fn signal(sig: i32, handler: usize) -> usize;
}

extern "C" fn resized(_: i32) {
    CHANGED.store(true, Ordering::Relaxed);
    super::wake::ring();
}

pub(super) struct Window {
    pub cells: (usize, usize),
    pub cell_pixels: Option<(usize, usize)>,
}

impl Window {
    // After Terminal::enter, whose own handler only wakes the loop and whose Drop restores the shell's.
    pub fn follow() -> Self {
        // SAFETY: the handler has the C signature signal takes, and touches only an atomic and the signal-safe wake.
        unsafe {
            signal(SIGWINCH, resized as *const () as usize);
        }
        Self::measured()
    }

    fn measured() -> Self {
        Self {
            cells: terminal::size(),
            cell_pixels: terminal::cell_pixels(),
        }
    }

    pub fn refresh(&mut self) {
        // Cleared before the read, so a resize during it is read again.
        if CHANGED.swap(false, Ordering::Relaxed) {
            *self = Self::measured();
        }
    }

    // The kernel tells only the foreground job, so a return from an editor or a stop asks again.
    pub fn changed(&self) {
        CHANGED.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_is_kept_until_something_says_it_changed() {
        let mut window = Window {
            cells: (1, 1),
            cell_pixels: Some((7, 7)),
        };
        window.refresh();
        assert_eq!((window.cells, window.cell_pixels), ((1, 1), Some((7, 7))));
        window.changed();
        window.refresh();
        assert_eq!(
            (window.cells, window.cell_pixels),
            (terminal::size(), terminal::cell_pixels())
        );
        window.cells = (1, 1);
        resized(SIGWINCH);
        window.refresh();
        assert_eq!(window.cells, terminal::size(), "a resize signal asks once");
        window.cells = (1, 1);
        window.refresh();
        assert_eq!(window.cells, (1, 1));
    }
}
