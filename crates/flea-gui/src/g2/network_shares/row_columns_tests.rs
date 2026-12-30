//! The browser's rows stand on the mark and name columns of the folder listing they cover.
use super::{
    browser::ShareView,
    input_tests::{catalog, palette},
};
use crate::list::{Metrics, Typeface};

#[gpui::test]
fn share_rows_stand_on_the_listings_columns(cx: &mut gpui::TestAppContext) {
    let (_root, catalog) = catalog();
    let (view, mut cx) = cx.add_window_view(|_, cx| ShareView::new(catalog, palette(), cx));
    view.update_in(&mut cx, |view, window, cx| {
        let names = vec!["one".into(), "two".into()];
        view.show("smb://nas/".into(), "nas".into(), names, 0, window, cx);
    });
    for text in 9..=20 {
        for dual in [false, true] {
            let face = Typeface::omarchy_default().at_base(text);
            view.update_in(&mut cx, |view, _, cx| {
                cx.set_global(face.clone());
                view.dual = dual;
            });
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx);
            });
            let want = Metrics::for_typeface(&face).for_dual(dual, face.body);
            view.read_with(&cx, |view, _| {
                let cache = view.cache.borrow();
                let columns = cache.as_ref().expect("the rows are laid out").columns;
                assert_eq!(
                    (columns.label_x(), columns.mark, columns.slot),
                    (want.label_x(), want.mark, want.slot),
                    "text {text} dual {dual}"
                );
            });
        }
    }
}
