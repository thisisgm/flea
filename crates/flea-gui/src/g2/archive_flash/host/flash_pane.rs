//! The flash view as its pane's cover, drawn in the pane's own slot as Trash is.
use super::*;

impl Shell {
    /// The covers a frame draws; a flash left on the second pane stays open, unseen, while one pane shows.
    pub(crate) fn flash_panes(
        &mut self,
        palette: &crate::list::Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Option<AnyElement>; 2] {
        let mut panes = [None, None];
        let side = self.operations.archive.flash_side;
        if self.flash_covers(side) {
            panes[side] = Some(self.flash_pane(palette, window, cx));
        }
        panes
    }

    fn flash_pane(
        &mut self,
        palette: &crate::list::Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let typeface = self.active_typeface();
        let catalog = self.locale.catalog.clone();
        let keyed = self.flash_has_keys(window, cx);
        let radius = self.corner;
        let mut view = self.operations.archive.flash.view(&catalog);
        view.focused &= keyed;
        let drives = (0..view.drives.len())
            .map(|at| {
                Rc::new(
                    cx.listener(move |shell: &mut Shell, _: &ClickEvent, window, cx| {
                        let effects = shell.operations.archive.flash.choose_drive(at);
                        shell.archive_effects(
                            shell.operations.archive.flash_side,
                            effects,
                            window,
                            cx,
                        );
                    }),
                ) as ClickTap
            })
            .collect();
        let image: ClickTap = Rc::new(cx.listener(
            |shell: &mut Shell, _: &ClickEvent, window, cx| {
                let effects = shell.operations.archive.flash.choose_image();
                shell.archive_effects(shell.operations.archive.flash_side, effects, window, cx);
            },
        ));
        let step: StepTap = Rc::new(cx.listener(
            |shell: &mut Shell, _: &MouseUpEvent, window, cx| {
                let effects = shell.operations.archive.flash.press_step();
                shell.archive_effects(shell.operations.archive.flash_side, effects, window, cx);
            },
        ));
        let hover: HoverTap = Rc::new(cx.listener(|shell: &mut Shell, over: &bool, _, cx| {
            shell
                .operations
                .archive
                .flash
                .set_action_hover(*over, cx.background_executor().now());
            cx.notify();
        }));
        let down: DownTap = Rc::new(cx.listener(|shell: &mut Shell, _: &MouseDownEvent, _, cx| {
            shell
                .operations
                .archive
                .flash
                .set_action_pressed(true, cx.background_executor().now());
            cx.notify();
        }));
        let up: UpTap = Rc::new(cx.listener(|shell: &mut Shell, _: &MouseUpEvent, _, cx| {
            shell
                .operations
                .archive
                .flash
                .set_action_pressed(false, cx.background_executor().now());
            cx.notify();
        }));
        let released = cx.listener(|shell: &mut Shell, _: &(), _, cx| {
            shell
                .operations
                .archive
                .flash
                .set_action_pressed(false, cx.background_executor().now());
            cx.notify();
        });
        let cancel: CancelTap = Rc::new(move |window, cx| released(&(), window, cx));
        let taps = FlashTaps {
            image: Some(image),
            drives,
            step: Some(step),
            hover: Some(hover),
            down: Some(down),
            up: Some(up),
            cancel: Some(cancel),
            action_probe: Some(self.operations.archive.flash_action.clone()),
        };
        // A hidden step action paints nothing, so the last frame's action is forgotten first.
        self.operations.archive.flash_action.set(None);
        let now = cx.background_executor().now();
        let press = *self.operations.archive.flash.press_anim(now);
        let drawn = StandIn.present_flash(FlashFrame {
            view: &view,
            i18n: &catalog,
            palette,
            chrome: theme.chrome(),
            typeface: &typeface,
            radius,
            dual: self.view == crate::window::startup::View::Dual,
            taps: &taps,
            press: &press,
            window,
            cx,
        });
        div()
            .id("op2-flash-layer")
            .debug_selector(|| "op2-flash-layer".into())
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell: &mut Shell, _: &MouseDownEvent, window, cx| {
                    shell.flash_take_keys(window, cx)
                }),
            )
            .child(drawn)
            .children(self.page_shield(self.operations.archive.flash_side, cx))
            .into_any_element()
    }
}
