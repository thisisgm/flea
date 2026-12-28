use crate::g2::{
    plugins::custom_icons,
    quick_look_overlay::{jail, raster},
};
use flea::ui_logic_open_with_properties::openwith::icons::Icons;
use gpui::{RenderImage, SvgRenderer};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};
#[cfg(unix)]
use std::os::fd::AsRawFd;

pub(super) fn render(
    key: &str,
    (size, scale, side): (u32, u32, u32),
    renderer: &SvgRenderer,
) -> Option<Arc<RenderImage>> {
    let (primary, fallback) = custom_icons::raster_candidates(key);
    // Sample: "\0theme\0Papirus\0video/mp4" selects Papirus and the video/mp4 icon.
    if let Some((theme, kind)) = primary
        .strip_prefix("\0theme\0")
        .and_then(|spec| spec.split_once('\0'))
    {
        let mut icons = Icons::session();
        if !theme.is_empty() {
            icons.theme = theme.to_owned();
        }
        return theme_fallback(
            kind,
            |icon| opened_icon(&icons.resolve(icon, size, scale)?, side, renderer),
            || fallback.and_then(|key| render_key(key, (size, scale, side), renderer)),
        );
    }
    render_key(primary, (size, scale, side), renderer)
        .or_else(|| fallback.and_then(|key| render_key(key, (size, scale, side), renderer)))
}

fn theme_fallback<T>(
    kind: &str,
    themed: impl Fn(&str) -> Option<T>,
    plugin: impl FnOnce() -> Option<T>,
) -> Option<T> {
    themed(&kind.replace('/', "-"))
        .or_else(plugin)
        .or_else(|| {
            let (major, _) = kind.split_once('/')?;
            themed(&format!("{major}-x-generic"))
        })
        .or_else(|| themed("unknown"))
}

fn render_key(
    key: &str,
    (size, scale, side): (u32, u32, u32),
    renderer: &SvgRenderer,
) -> Option<Arc<RenderImage>> {
    // Sample: "\0pack\0/home/user/icons/work\0/home/user/icons/work/movie.svg".
    if let Some((root, asset)) = key
        .strip_prefix("\0pack\0")
        .and_then(|text| text.split_once('\0'))
    {
        let asset = Path::new(asset);
        let (file, _) = flea::custom_icons::open_pack_asset(root.as_ref(), asset)?;
        return decode(file, asset, side, renderer);
    }
    let direct = flea::ui_logic_context_menus::places::decode_file_uri(key);
    let path = flea::bytename::text_path(direct.as_deref().unwrap_or(key));
    if path.is_absolute() {
        return opened_icon(&path, side, renderer);
    }
    opened_icon(&Icons::session().resolve(key, size, scale)?, side, renderer)
}

fn opened_icon(path: &Path, side: u32, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
    let file = flea::custom_icons::open_image(path)?;
    decode(file, path, side, renderer)
}

fn decode(file: File, asset: &Path, side: u32, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
    use flea::ui_logic_preview_core::pixels::{is_vector_name, within_decode_bound};
    let name = asset.file_name()?.to_str()?;
    if !within_decode_bound(name, file.metadata().ok()?.len()) {
        return None;
    }
    if is_vector_name(name) {
        let bytes = raster::read_open(file, name).ok()?;
        return raster::default_raster(renderer.clone())(&bytes, (side, side)).ok();
    }
    #[cfg(unix)]
    let descriptor = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    #[cfg(not(unix))]
    let descriptor = asset.to_path_buf();
    let image = jail::decode(&descriptor, (side, side), jail::Mode::First, &|| true).ok();
    drop(file);
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themed_mime_uses_plugin_before_generic_and_unknown() {
        let exact = |name: &str| (name == "video-mp4").then_some("exact");
        let generic = |name: &str| (name == "video-x-generic").then_some("generic");
        let unknown = |name: &str| (name == "unknown").then_some("unknown");
        let plugin = || Some("plugin");
        assert_eq!(theme_fallback("video/mp4", exact, plugin), Some("exact"));
        assert_eq!(theme_fallback("video/mp4", generic, plugin), Some("plugin"));
        assert_eq!(
            theme_fallback("video/mp4", generic, || None),
            Some("generic")
        );
        assert_eq!(
            theme_fallback("video/mp4", unknown, || None),
            Some("unknown")
        );
        assert_eq!(theme_fallback("video/mp4", |_| None, || None::<&str>), None);
    }
}
