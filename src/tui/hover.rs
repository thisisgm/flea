//! All-motion mouse reports, on only while an overlay highlights the row under the pointer.
use super::model::Model;

// What the terminal was last told. Entering the screen again turns all-motion reports off, so every return resets it.
#[derive(Default)]
pub struct Hover(bool);
impl Hover {
    pub fn reset(&mut self) {
        self.0 = false;
    }
    // The bytes that bring the terminal to what the model needs, or None while it already is.
    pub fn follow(&mut self, m: &Model) -> Option<&'static str> {
        let wanted = m.menu
            || m.places.is_open()
            || m.deletion.is_some()
            || m.printing.card.is_some()
            || m.converting.card.is_some()
            || m.combining.card.is_some();
        if std::mem::replace(&mut self.0, wanted) == wanted {
            return None;
        }
        Some(if wanted {
            "\x1b[?1003h"
        } else {
            "\x1b[?1003l\x1b[?1002h"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_menu_asks_for_motion_again_after_the_screen_returns() {
        let mut m = Model::new("/".into(), &crate::jsondoc::Json::Null);
        let mut hover = Hover::default();
        assert_eq!(hover.follow(&m), None);
        m.menu = true;
        assert_eq!(hover.follow(&m), Some("\x1b[?1003h"));
        assert_eq!(hover.follow(&m), None);
        hover.reset();
        assert_eq!(hover.follow(&m), Some("\x1b[?1003h"), "a resume keeps the menu");
        m.menu = false;
        assert_eq!(hover.follow(&m), Some("\x1b[?1003l\x1b[?1002h"));
        hover.reset();
        assert_eq!(hover.follow(&m), None, "a resume with no overlay stays quiet");
    }
}
