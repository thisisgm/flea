//! The NETWORK heading plus: its press opens Add a Network Share through the rows model.
use super::*;

pub(super) fn paint_add(add: Rect, ink: gpui::Hsla, window: &mut Window) {
    for stroke in add_strokes(add, window.scale_factor()) {
        window.paint_quad(fill(box_of(stroke), ink));
    }
}

/// Plus arm span as a fraction of the add slot.
const ADD_SPAN: f32 = 0.75;

fn add_strokes(add: Rect, scale: f32) -> [Rect; 2] {
    let weight = scale.round().max(1.);
    let reach = ((add.width * ADD_SPAN * scale - weight) / 2.)
        .round()
        .max(0.);
    let stroke_start = |center: f32| {
        // Center on a logical pixel, then round the stroke edge to a device pixel.
        let center = center.ceil() - 0.5;
        (center * scale - weight / 2.).round()
    };
    let x = stroke_start(add.x + add.width / 2.);
    let y = stroke_start(add.y + add.height / 2.);
    let length = (2. * reach + weight) / scale;
    let weight = weight / scale;
    [
        Rect::new(x / scale, (y - reach) / scale, weight, length),
        Rect::new((x - reach) / scale, y / scale, length, weight),
    ]
}

impl RailElement {
    /// The plus answers a press on a box at least the hit minimum, centred on its ink, and the row under it never sees that press.
    pub(super) fn listen_add(&self, add: Rect, window: &mut Window) {
        let hit = add_hit(add);
        let model = Rc::clone(&self.model);
        let producer = self.producer.clone();
        window.on_mouse_event(move |event: &gpui::MouseDownEvent, phase, _, cx| {
            let at = crate::rail::geometry::Point {
                x: f32::from(event.position.x),
                y: f32::from(event.position.y),
            };
            if phase != gpui::DispatchPhase::Bubble
                || event.button != gpui::MouseButton::Left
                || !hit.contains(at)
            {
                return;
            }
            model.borrow_mut().add_presses += 1;
            producer.update(cx, |_, cx| cx.notify());
            cx.stop_propagation();
        });
    }
}

/// The plus's press box: at least the hit minimum, centred on its painted ink.
pub fn add_hit(add: Rect) -> Rect {
    let side = add.width.max(HIT_MIN);
    Rect::new(
        add.x + (add.width - side) / 2.,
        add.y + (add.height - side) / 2.,
        side,
        side,
    )
}

/// Theme.hitMin, the smallest box a pointer target answers on.
pub(crate) const HIT_MIN: f32 = 24.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_add_strokes_snap_to_pixels_at_each_scale() {
        let slot = Rect::new(166., 147.5, 12., 12.);
        let at_one = [Rect::new(171., 149., 1., 9.), Rect::new(167., 153., 9., 1.)];
        assert_eq!(add_strokes(slot, 1.), at_one);
        assert_eq!(add_strokes(slot, 2.), at_one);

        let fractional_slot = Rect::new(166.25, 147.05, 12., 12.);
        let scale = 1.25;
        let [vertical, horizontal] = add_strokes(fractional_slot, scale);
        assert_eq!(vertical.width, horizontal.height);
        assert_eq!(vertical.height, horizontal.width);
        for stroke in [vertical, horizontal] {
            for edge in [
                stroke.x,
                stroke.y,
                stroke.x + stroke.width,
                stroke.y + stroke.height,
            ] {
                let device = edge * scale;
                assert!((device - device.round()).abs() < 0.0001);
            }
        }
    }
}
