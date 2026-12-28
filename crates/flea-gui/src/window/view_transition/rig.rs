//! The production Shell under Root, walked through every place a pane can show at a chosen size, text size and sidebar.
use crate::{
    backend::Event as BackendEvent,
    presentation::Fonts,
    state::Shell,
    visual::{contract::Spec, Pending, Probe},
    window::{
        composition::Geometry,
        dispatch::test_shell::{land, open_root_with, row},
        pane::PaneHost,
        startup::View,
    },
};
use flea::{
    jsondoc::{self, Json},
    protocol::Reply,
};
use gpui::{px, size, Context, Entity, TestAppContext, VisualTestContext, Window};

pub(super) const SIZES: [(f32, f32); 4] =
    [(560., 720.), (900., 700.), (1280., 800.), (1920., 1080.)];

/// What stands in a pane besides its plain folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Trash,
    Flash,
    Shares,
    Search,
    Filter,
    Jump,
}

pub(super) const PLACES: [Place; 6] = [
    Place::Trash,
    Place::Flash,
    Place::Shares,
    Place::Search,
    Place::Filter,
    Place::Jump,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Sidebar {
    Docked,
    Overlay,
    Hidden,
}

pub(super) const SIDEBARS: [Sidebar; 3] = [Sidebar::Docked, Sidebar::Overlay, Sidebar::Hidden];

/// The shared bars as the frame laid them and as it painted them; no pane's content may move any of it.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Bars {
    pub laid: [[f32; 4]; 4],
    pub pane: [f32; 2],
    pub painted: Vec<(&'static str, Option<[f32; 4]>)>,
}

pub(super) struct Rig<'a> {
    pub shell: Entity<Shell>,
    pub cx: &'a mut VisualTestContext,
}

impl<'a> Rig<'a> {
    pub fn new(cx: &'a mut TestAppContext, (width, height): (f32, f32)) -> Self {
        let (shell, cx) = open_root_with(cx, r#""keys":"default","view":"list""#, None);
        cx.update(|_, cx| cx.set_reduce_motion(true));
        let rows = (0..40)
            .map(|at| row(&format!("entry-{at:02}"), at % 4 == 0))
            .collect();
        land(&shell, cx, "/files", rows, 2);
        let mut rig = Self { shell, cx };
        rig.resize(width, height);
        rig
    }

    /// The second Dual pane, landed on a folder of its own; leaving Dual may let it go again.
    fn right_pane(&mut self) {
        self.edit(|shell, window, cx| {
            if shell.panes[1].is_some() {
                return;
            }
            let mut right = PaneHost::new("/right".into(), None, 620., &shell.locale);
            right.pane.use_executor(cx.background_executor().clone());
            let face = shell.active_typeface();
            right.list.borrow_mut().set_typeface(face);
            shell.panes[1] = Some(right);
            shell.lifecycle.attach(1);
            let rows = (0..4)
                .map(|at| row(&format!("right-{at}"), false))
                .collect();
            let pane = &shell.panes[1].as_ref().unwrap().pane;
            let listed = Reply::Listed {
                path: "/right".into(),
                total: 4,
            };
            let listed = BackendEvent::test_listed(listed, Default::default(), pane);
            shell.receive(1, listed, window, cx);
            let rows = Reply::Rows {
                start: 0,
                rows,
                listing: 1,
            };
            let pane = &shell.panes[1].as_ref().unwrap().pane;
            let rows = BackendEvent::test_answer(rows, pane);
            shell.receive(1, rows, window, cx);
        });
    }

    pub fn edit<R>(
        &mut self,
        change: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        self.cx
            .update(|window, cx| shell.update(cx, |shell, cx| change(shell, window, cx)))
    }

    /// Two frames: a view told of a change while the first one draws repaints in the second, as it does on screen.
    pub fn draw(&mut self) {
        for _ in 0..2 {
            self.frame();
            self.cx.run_until_parked();
        }
    }

    pub fn frame(&mut self) {
        let pid = std::process::id().to_string();
        self.edit(|shell, _, _| {
            // A scene of no size is never presented, so it only hands this frame's painted rects to the probe.
            let mut spec = Spec::parse(&pid, "g1-01-list-r0", r#"{"path":"/fixture"}"#).unwrap();
            spec.width = 0;
            let (answer, _) = std::sync::mpsc::sync_channel(1);
            shell.visual.pending = Some(Pending { spec, answer });
            shell.visual.probe = Probe::default();
        });
        self.paint();
        self.edit(|shell, _, _| shell.visual.pending = None);
    }

    /// One frame without the probe's scene, which puts the cursor and the scroll back on the first row.
    pub fn paint(&mut self) {
        self.cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
    }

    pub fn resize(&mut self, width: f32, height: f32) {
        self.cx.simulate_resize(size(px(width), px(height)));
        self.draw();
    }

    pub fn text(&mut self, base: u32) {
        self.cx.update(|_, cx| {
            cx.set_global(Fonts::from_sources(
                &format!("[font]\nbase-size={base}"),
                "",
                "sans-serif".into(),
            ))
        });
        self.draw();
    }

    pub fn sidebar(&mut self, sidebar: Sidebar) {
        let places = match sidebar {
            Sidebar::Docked => r#"{"places":{"rail":"shown","autoHide":false}}"#,
            Sidebar::Overlay => r#"{"places":{"rail":"shown","autoHide":true}}"#,
            Sidebar::Hidden => r#"{"places":{"rail":"hidden","autoHide":false}}"#,
        };
        self.edit(|shell, _, cx| {
            let patch = jsondoc::parse(places).unwrap();
            crate::g2::settings_pages::seams::merge(&mut shell.launch.settings.data, &patch);
            cx.notify();
        });
        self.draw();
    }

    pub fn view(&mut self, view: View) {
        if view == View::Dual {
            self.right_pane();
        }
        self.edit(|shell, window, cx| {
            if view == View::Dual {
                shell.dual_focus.retire.cancel();
                shell.view = view;
            } else {
                shell.apply_view(view, window, cx);
            }
            // The rig's folder has no neighbours to wait for.
            if let Some(columns) = shell.panes[0].as_mut().unwrap().columns.as_mut() {
                columns.entering = false;
            }
            shell.focus_pane(0, cx);
            window.focus(&shell.focus, cx);
            cx.notify();
        });
        self.draw();
    }

    pub fn density(&mut self, density: &str) {
        self.edit(|shell, window, cx| {
            let patch = jsondoc::parse(&format!(r#"{{"density":"{density}"}}"#)).unwrap();
            let document = flea::uistate::patched(&shell.launch.settings.data, &patch).unwrap();
            let update = crate::window::settings::store::Update::Loaded {
                document,
                through: 0,
                saved: false,
            };
            shell.receive_settings(update, window, cx);
        });
        self.draw();
    }

    pub fn focus(&mut self, side: usize) {
        self.edit(|shell, window, cx| {
            shell.focus_pane(side, cx);
            window.focus(&shell.focus, cx);
        });
        self.draw();
    }

    pub fn act(&mut self, action: &str) {
        let known = self.edit(|shell, window, cx| shell.tab_action(action, window, cx));
        assert!(known, "{action} is a tab action");
        self.draw();
    }

    pub fn enter(&mut self, place: Place, side: usize) {
        self.edit(|shell, _, cx| shell.focus_pane(side, cx));
        match place {
            Place::Trash => {
                self.edit(|shell, window, cx| {
                    shell.mount_trash(window, cx);
                    let trash = shell.trash.as_ref().unwrap().pane.clone();
                    trash.update(cx, |pane, _| pane.monitor_start = None);
                    assert!(shell.trash_action("openTrash", window, cx));
                });
                self.trash_answer("list", r#", "total":1,"start":0,"present":["trash:///a"],"rows":[{"uri":"trash:///a","original":"/files/a.txt","identity":"a","size":6}]"#);
                self.trash_answer("summary", r#", "bytes":6,"partial":false"#);
            }
            Place::Flash => self.edit(|shell, _, cx| {
                let archive = &mut shell.operations.archive;
                archive.flash_side = side;
                let _ = archive.flash.open_with_image("/files/disk.img");
                cx.notify();
            }),
            Place::Shares => self.edit(|shell, window, cx| {
                let origin = shell.network_origin(side);
                let shares = shell
                    .rail
                    .as_ref()
                    .unwrap()
                    .network
                    .as_ref()
                    .unwrap()
                    .shares
                    .clone();
                shares.update(cx, |shares, cx| {
                    let names = vec!["Docs".into(), "Media".into()];
                    shares.show("smb://nas/".into(), "nas".into(), names, origin, window, cx)
                });
                cx.notify();
            }),
            Place::Search => self.search(side, true),
            Place::Filter => self.edit(|shell, window, cx| {
                assert!(shell.filter_action("filter", window, cx));
            }),
            Place::Jump => self.edit(|shell, window, cx| {
                assert!(shell.jump_action("jumpTo", window, cx));
            }),
        }
        self.draw();
        assert!(self.shows(place, side), "{place:?} stands on side {side}");
    }

    pub fn leave(&mut self, place: Place, side: usize) {
        match place {
            Place::Trash => self.edit(|shell, _, cx| {
                let trash = shell.trash.as_ref().unwrap().pane.clone();
                trash.update(cx, |pane, cx| pane.back_pressed(cx));
            }),
            Place::Flash => self.edit(|shell, _, cx| {
                let _ = shell.operations.archive.flash.close();
                cx.notify();
            }),
            Place::Shares => self.edit(|shell, _, cx| {
                let shares = shell
                    .rail
                    .as_ref()
                    .unwrap()
                    .network
                    .as_ref()
                    .unwrap()
                    .shares
                    .clone();
                shares.update(cx, |shares, cx| shares.close(cx));
                cx.notify();
            }),
            Place::Search => self.search(side, false),
            Place::Filter => self.edit(|shell, _, cx| {
                shell.filter_update(
                    side,
                    |filter, pane| {
                        filter.close(pane);
                        None
                    },
                    cx,
                )
            }),
            Place::Jump => self.edit(|shell, _, cx| shell.close_jump_if_up(side, cx)),
        }
        self.focus(0);
        assert!(!self.shows(place, side), "{place:?} left side {side}");
    }

    fn search(&mut self, side: usize, on: bool) {
        use flea::ui_logic_file_search::Mode;
        self.edit(|shell, window, cx| {
            // The first pane has a backend, so its search opens as the key opens it.
            if on && side == 0 {
                assert!(shell.search_action("search", window, cx));
                return;
            }
            let host = shell.panes[side].as_mut().unwrap();
            host.search.owner.session.mode = if on { Mode::Typing } else { Mode::Off };
            host.pane.state.search = on;
            cx.notify();
        });
    }

    pub fn trash_answer(&mut self, op: &str, fields: &str) {
        self.edit(|shell, window, cx| {
            let host = shell.trash.as_ref().unwrap();
            let id = host.pane.read(cx).view().request_id;
            let line = format!(r#"{{"t":"trashbrowse","id":{id},"op":"{op}","ok":true{fields}}}"#);
            shell.receive(host.side, BackendEvent::TrashLine(line), window, cx);
        });
        self.draw();
    }

    pub fn shows(&mut self, place: Place, side: usize) -> bool {
        self.edit(|shell, _, cx| match place {
            Place::Trash => shell.slots.covers[side].is_some(),
            Place::Flash => shell.flash_covers(side),
            Place::Shares => {
                let network = shell.rail.as_ref().unwrap().network.as_ref().unwrap();
                let model = &network.shares.read(cx).model;
                model.open && shell.network_origin_side(model.origin) == Some(side)
            }
            Place::Search => shell.panes[side].as_ref().unwrap().search.owner.active(),
            Place::Filter => shell.panes[side].as_ref().unwrap().filter.owner.up(),
            Place::Jump => shell.panes[side].as_ref().unwrap().jump.owner.up(),
        })
    }

    pub fn geometry(&mut self) -> Geometry {
        self.edit(|shell, window, _| shell.geometry(window))
    }

    /// The rect the last frame painted for one of the window's named surfaces.
    pub fn painted(&mut self, id: &str) -> Option<[f32; 4]> {
        let roles = self.edit(|shell, _, _| shell.visual.probe.json(&Json::Null));
        let role = roles
            .get("roles")?
            .as_array()?
            .iter()
            .rev()
            .find(|role| role.get("id").and_then(Json::as_str) == Some(id))?;
        let rect = role.get("rect")?.as_array()?;
        Some([0, 1, 2, 3].map(|at| rect[at].as_f64().unwrap() as f32))
    }

    pub fn bars(&mut self) -> Bars {
        let geometry = self.geometry();
        let laid = [
            &geometry.chrome,
            &geometry.tabs,
            &geometry.rail,
            &geometry.status,
        ]
        .map(|rect| [rect.x, rect.y, rect.width, rect.height]);
        Bars {
            laid,
            pane: [geometry.panes[0].y, geometry.panes[0].height],
            painted: ["chrome", "status"]
                .map(|id| (id, self.painted(id)))
                .to_vec(),
        }
    }

    pub fn done(self) {
        self.shell
            .update(self.cx, |shell, _| shell.stop_for_app_quit());
    }
}
