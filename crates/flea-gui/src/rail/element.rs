//! The custom rail Element prepares text and publishes its current geometry.
use super::accessibility::{Control, Target};
use super::*;
use crate::accessibility::Viewport;

impl RailElement {
    pub fn new(
        model: Rc<RefCell<RowsModel>>,
        laid: Rc<RefCell<Laid>>,
        typeface: Typeface,
        producer: gpui::Entity<crate::g2::rail_places::producer::Producer>,
    ) -> Self {
        let detail_face = Typeface {
            font: gpui::Font {
                features: gpui::FontFeatures::new([(
                    gpui::FontFeatureTag::expect_valid(*b"tnum"),
                    1,
                )]),
                ..typeface.font.clone()
            },
            ..typeface.clone()
        };
        Self {
            model,
            laid,
            typeface,
            detail_face,
            producer,
        }
    }
}

impl Element for RailElement {
    type RequestLayoutState = ();
    type PrepaintState = (Ready, Viewport<Target>, Option<(String, Vec<Control>)>);

    fn id(&self) -> Option<ElementId> {
        Some("places-rail".into())
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        Some(gpui::Role::Navigation)
    }

    fn a11y_synthetic_children(
        &mut self,
        (_, viewport, controls): &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        if let Some((label, controls)) = controls {
            builder.parent_node().set_label(std::mem::take(label));
            self.accessible_rows(viewport, controls, builder);
        }
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (crate::accessibility::fill_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let ready = self.prepaint_rows(bounds, window, cx);
        let controls = window
            .is_a11y_active()
            .then(|| self.accessible_controls(cx));
        (ready, Viewport::new(bounds, window), controls)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (ready, viewport, _): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.accessible_actions(viewport, window);
        self.paint_rows(bounds, ready, window, cx);
    }
}
