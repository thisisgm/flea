//! The HTML capture reports an image only for the document whose page was painted.
use super::{code, html, Palette};
use gpui::{font, px, size, AppContext, RenderImage, TestAppContext, TestDispatcher, WindowHandle};
use std::sync::Arc;

fn frame(cx: &mut TestAppContext, handle: WindowHandle<html::HtmlView>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .unwrap();
}

#[test]
fn html_capture_drawn_resets_when_a_new_document_loads() {
    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        gpui_platform::current_platform(true).text_system(),
    );
    let handle = cx.open_window(size(px(600.), px(400.)), |_, cx| {
        let ink = crate::palette::Theme::default().foreground;
        let parts = html::SourceParts {
            typeface: code::Typeface {
                font: font("monospace"),
                body: px(14.),
                caption: px(12.),
            },
            palette: code::Palette {
                foreground: ink,
                muted: ink,
                muted_frame: ink,
                gutter: ink,
                inks: [ink; 7],
            },
            metrics: code::Metrics {
                inset: 14.,
                top: 41.,
                right: 20.,
                row: 20.,
                gap: 9.,
                state_mark: 32.,
            },
        };
        let mut view = html::HtmlView::new(
            "look",
            Palette {
                background: crate::palette::Theme::default().background,
            },
            html::Metrics {
                row_height: 31.,
                radius: 0.,
                round_top: false,
            },
            parts,
            ("file".into(), b"<svg/>"),
            cx,
        );
        let image = Arc::new(RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::new(12, 32),
        )]));
        view.image = Some((1, image, (1200, 3200)));
        view
    });
    frame(&mut cx, handle);
    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(
                view.captured_image.get(),
                (true, true),
                "the page was painted"
            )
        })
        .unwrap();
    handle
        .update(&mut cx, |view, _, cx| {
            view.set_path("/other/page.html", 64, false, cx);
        })
        .unwrap();
    frame(&mut cx, handle);
    handle
        .update(&mut cx, |view, _, _| {
            assert_eq!(
                view.captured_image.get(),
                (false, false),
                "a new document carries no earlier page's drawn flag"
            )
        })
        .unwrap();
}

#[test]
fn html_and_markdown_release_drop_atlas_images() {
    use super::markdown;
    use gpui::{canvas, div, Entity, IntoElement, ParentElement, Render, Styled};

    struct Host {
        html: Option<Entity<html::HtmlView>>,
        md: Option<Entity<markdown::MarkdownView>>,
        seed: Option<Arc<RenderImage>>,
    }

    impl Render for Host {
        fn render(
            &mut self,
            _: &mut gpui::Window,
            _: &mut gpui::Context<Self>,
        ) -> impl IntoElement {
            let mut root = div();
            if let Some(view) = &self.html {
                root = root.child(view.clone());
            }
            if let Some(view) = &self.md {
                root = root.child(view.clone());
            }
            if let Some(image) = self.seed.as_ref().cloned() {
                root = root.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            let _ = window.paint_image(
                                bounds,
                                bounds,
                                gpui::Corners::default(),
                                image,
                                0,
                                false,
                            );
                        },
                    )
                    .w(px(16.))
                    .h(px(16.)),
                );
            }
            root
        }
    }

    let mut cx = TestAppContext::build_with_text_system(
        TestDispatcher::new(0),
        None,
        gpui_platform::current_platform(true).text_system(),
    );
    let html_image = Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::new(12, 32),
    )]));
    let md_image = Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::new(16, 16),
    )]));
    let html_id = html_image.id;
    let md_id = md_image.id;

    let handle = cx.open_window(size(px(600.), px(400.)), |_, cx| {
        let theme = crate::palette::Theme::default();
        let ink = theme.foreground;
        let parts = html::SourceParts {
            typeface: code::Typeface {
                font: font("monospace"),
                body: px(14.),
                caption: px(12.),
            },
            palette: code::Palette {
                foreground: ink,
                muted: ink,
                muted_frame: ink,
                gutter: ink,
                inks: [ink; 7],
            },
            metrics: code::Metrics {
                inset: 14.,
                top: 41.,
                right: 20.,
                row: 20.,
                gap: 9.,
                state_mark: 32.,
            },
        };
        let html_view = cx.new(|cx| {
            let mut view = html::HtmlView::new(
                "look",
                Palette {
                    background: theme.background,
                },
                html::Metrics {
                    row_height: 31.,
                    radius: 0.,
                    round_top: false,
                },
                parts,
                ("file".into(), b"<svg/>"),
                cx,
            );
            view.image = Some((1, Arc::clone(&html_image), (1200, 3200)));
            view
        });
        let md_view = cx.new(|cx| {
            let mut view = markdown::MarkdownView::new(
                markdown::Palette {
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
                },
                markdown::Tokens {
                    body: 14.,
                    theme_body: 14.,
                    caption: 12.,
                    gap: 8.,
                    hairline: 1.,
                    row_pad_x: 12.,
                    row_pad_y: 6.,
                    mark: 16.,
                    state_mark: 32.,
                    source_line: None,
                    column: false,
                },
                markdown::Faces::omarchy_default(),
                "look",
                &crate::test_catalogs::english(),
                cx,
            );
            view.doc
                .art
                .insert(markdown::Art::Figure(0), Arc::clone(&md_image));
            view
        });
        Host {
            html: Some(html_view),
            md: Some(md_view),
            seed: Some(Arc::clone(&md_image)),
        }
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        assert!(window.has_image_frame_atlas_entry(html_id, 0));
        assert!(window.has_image_frame_atlas_entry(md_id, 0));
    })
    .unwrap();
    drop(html_image);
    drop(md_image);

    handle
        .update(&mut cx, |host, _, _| {
            host.html = None;
            host.md = None;
            host.seed = None;
        })
        .unwrap();
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, _| {
        assert!(!window.has_image_frame_atlas_entry(html_id, 0));
        assert!(!window.has_image_frame_atlas_entry(md_id, 0));
    })
    .unwrap();
}
