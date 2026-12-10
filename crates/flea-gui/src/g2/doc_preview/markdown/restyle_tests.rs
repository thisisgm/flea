use super::{assets::Decoded, style::hex, worker, *};
use crate::{
    palette::Theme,
    window::{glass, selection_preview::docs::Doc as PreviewDoc},
};
use flea::ui_logic_doc_preview::markdown::{
    self as md, markdown_figure::Theme as FigureTheme, FigureKind,
};
use gpui::{RenderImage, TestAppContext, WindowBackgroundAppearance as Appearance};

const LINK_BLOCK: usize = 1;
const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" viewBox="0 -8 10 10"><rect y="-8" width="10" height="10"/></svg>"#;

fn preview(theme: Theme, cx: &mut Context<MarkdownView>) -> MarkdownView {
    let palette = Palette {
        background: theme.background,
        code: theme.surface,
        surface: theme.surface,
        foreground: theme.foreground,
        bright: theme.foreground_bright,
        muted: theme.muted,
        figure_muted: theme.muted,
        muted_frame: theme.muted_frame,
        accent_frame: theme.accent_frame,
        inks: theme.code_inks,
    };
    let mut view = MarkdownView::new(
        palette,
        super::vf4_tests::tokens(true),
        Faces::omarchy_default(),
        "column",
        &crate::test_catalogs::english(),
        cx,
    );
    view._tasks.clear();
    view
}

fn cache_formula(view: &mut MarkdownView, theme: &FigureTheme, cx: &mut Context<MarkdownView>) {
    view.figures.update(cx, |host, _| {
        let service = &mut host.service;
        service.available = true;
        service.disk.available = false;
        let id = service.ask(FigureKind::Math, "x", false, theme, 0);
        service.helper_started(0);
        service.helper_line(
            &format!(r#"{{"id":{id},"svg":"{}"}}"#, flea::json::escape(SVG)),
            0,
        );
        let _ = service.take_commands();
        assert!(service
            .cached(FigureKind::Math, "x", theme, false)
            .is_some());
        service.available = false;
    });
}

fn settle_parse(view: &mut MarkdownView, old_seq: u64, cx: &mut Context<MarkdownView>) {
    if view.doc.seq == old_seq {
        return;
    }
    let result = loop {
        match view
            .workers
            .replies
            .recv_blocking()
            .expect("Markdown worker closed")
        {
            reply @ worker::Reply::Parsed { seq, .. } if seq == view.doc.seq => break reply,
            worker::Reply::Read { seq, .. } if seq == view.doc.seq => {
                panic!("the palette change should parse the cached text");
            }
            _ => {}
        }
    };
    view.reply(result, cx);
}

#[gpui::test]
fn glass_restyles_markdown_links_and_reasks_formulas_without_scrolling(cx: &mut TestAppContext) {
    let colors =
        "background='#2e3440'\ndark_background='#222730'\nforeground='#d8dee9'\naccent='#81a1c1'";
    let theme = Theme {
        glass: glass::Inputs::resolve(colors, "", "", false, true),
        ..Theme::from_text(colors)
    };
    let (view, cx) = cx.add_window_view(move |_, cx| preview(theme, cx));
    let mounted = PreviewDoc::Markdown(view.clone());
    let art = Art::Formula(0);
    let image = Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::new(1, 1),
    )]));
    let (old_seq, old_ticket) = cx.update(|window, cx| {
        cx.set_global(theme);
        glass::mount(window, Appearance::Opaque, cx);
        view.update(cx, |view, cx| {
            let text: Arc<str> = format!(
                "First paragraph\n\n[A link](https://example.com) $x$ and $y$.{}",
                "\n\nAnother paragraph".repeat(10)
            )
            .into();
            let chrome = hex(view.palette.code);
            let ink = hex(view.palette.foreground);
            let blocks = md::blocks(
                &text,
                &md::Ctx {
                    dir: "/",
                    chrome: &chrome,
                    ink: &ink,
                    words: &md::Words::english(),
                },
            );
            view.doc.take(worker::Parsed::of(blocks), true);
            assert!(view.doc.blocks()[LINK_BLOCK].text().contains(&ink));
            assert_eq!(view.doc.parsed.asks.formulas.as_slice(), ["x", "y"]);
            view.path = Some("/markdown-restyle-cached.md".into());
            view.doc.text = Some(text);
            view.doc.status = Status::Ready;
            view.doc.shown = true;
            view.doc.seq = 1;
            view.doc.formula_boxes.insert(0, (10., 8., 2.));
            view.decoded(
                Decoded::Svg {
                    seq: 1,
                    art,
                    image: Some((Arc::clone(&image), (10., 10.))),
                },
                cx,
            );
            assert!(view.doc.assets.formulas.contains_key(&0));
            view.figures
                .update(cx, |host, _| host.service.available = false);
            view.ask_for(LINK_BLOCK, cx);
            let ticket = view.doc.formula_sources["y"];
            view.active = true;
            view.scroll = 43.;
            view.source.top = 3;
            view.source.offset = 5.;
            view.frame = (500., 150.);
            (view.doc.seq, ticket)
        })
    });

    cx.update(|window, cx| {
        glass::mount(window, Appearance::Transparent, cx);
        let lifted = glass::producers::document_theme(window, cx);
        assert_ne!(hex(lifted.foreground), hex(theme.foreground));
        view.update(cx, |view, cx| {
            let expected = FigureTheme {
                fg: hex(lifted.foreground),
                muted: hex(lifted.muted),
                accent: hex(lifted.accent_frame),
                ..view.figure_theme(FigureKind::Math)
            };
            cache_formula(view, &expected, cx);
            view.doc.formula_tickets.insert(old_ticket, vec![1]);
        });
        mounted.restyle_inks(lifted, lifted.muted, cx);
        view.update(cx, |view, cx| {
            settle_parse(view, old_seq, cx);
            let markup = view.doc.blocks()[LINK_BLOCK].text();
            assert!(
                markup.contains(&hex(lifted.foreground)),
                "stale link ink in {markup}"
            );
            assert!(!markup.contains(&hex(theme.foreground)));
            assert!(view.doc.art.is_empty());
            assert!(view.doc.assets.formulas.is_empty());
            assert!(view
                .doc
                .released
                .iter()
                .any(|held| Arc::ptr_eq(held, &image)));
            assert_ne!(view.doc.formula_sources["y"], old_ticket);
            view.figure_done(
                &FigureDone {
                    ticket: old_ticket,
                    svg: SVG.into(),
                    error: String::new(),
                },
                cx,
            );
            assert!(!view.doc.formula_boxes.contains_key(&1));
            let late = Arc::new(RenderImage::new(vec![image::Frame::new(
                image::RgbaImage::new(1, 1),
            )]));
            view.decoded(
                Decoded::Svg {
                    seq: old_seq,
                    art,
                    image: Some((Arc::clone(&late), (10., 10.))),
                },
                cx,
            );
            assert!(view.doc.art.is_empty());
            assert!(!view.doc.formulas_settled.contains(&0));
            assert!(view
                .doc
                .released
                .iter()
                .any(|held| Arc::ptr_eq(held, &late)));
            assert_eq!(
                (view.scroll, view.source.top, view.source.offset),
                (43., 3, 5.)
            );
            assert_eq!(view.view, View::Rendered);
        });
    });
    cx.run_until_parked();
    view.update(cx, |view, cx| {
        // Only the expected new theme was cached, so any other ask returns a failed figure.
        assert_eq!(view.doc.formula_boxes.get(&0), Some(&(10., 8., 2.)));
        assert_eq!(view.doc.formula_boxes.get(&1), None);
        let done = view
            .decoder
            .decoded
            .recv_blocking()
            .expect("formula decoded");
        view.decoded(done, cx);
        assert!(view.doc.art.contains_key(&art));
        assert_eq!(view.scroll, 43.);
    });
}
