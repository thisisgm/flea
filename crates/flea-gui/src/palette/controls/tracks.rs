use super::{color, contrasting, ink_on, role, Hsla};

pub(crate) fn track(ground: Hsla, accent: Hsla) -> (Hsla, Hsla) {
    type Track = ((Hsla, Hsla), (Hsla, Hsla));
    thread_local! { static LAST: std::cell::Cell<Option<Track>> = const { std::cell::Cell::new(None) }; }
    let key = (ground, accent);
    if let Some((_, pair)) = LAST.get().filter(|(cached, _)| *cached == key) {
        return pair;
    }
    let base = color(ground).alpha(1.).quantized();
    let extreme = contrasting(base);
    let rest = ink_on(base, extreme, &[base], 3.02);
    let played = ink_on(color(accent).quantized(), extreme, &[base, rest], 3.02);
    let pair = (role(rest), role(played));
    LAST.set(Some((key, pair)));
    pair
}

pub(crate) fn volume_track(ground: Hsla, accent: Hsla, bright: Hsla) -> ([Hsla; 3], [Hsla; 3]) {
    let (rest, played) = track(ground, accent);
    let surface = color(ground).alpha(1.).quantized();
    let thumb = ink_on(
        color(bright).quantized(),
        contrasting(surface),
        &[surface],
        7.05,
    );
    ([rest, played, played], [rest, played, role(thumb)])
}
