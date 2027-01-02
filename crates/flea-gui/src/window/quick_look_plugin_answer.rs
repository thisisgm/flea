//! Decode the previewer's reply off the UI thread and pin a paged PNG until its view retires.
use crate::g2::{
    plugins::Response,
    quick_look_overlay::{photo::imagesize, PluginPage},
};
use flea::{jsondoc::Json, plugin_runtime::protocol};
use std::{
    fs::OpenOptions,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::PathBuf,
    sync::Arc,
};

pub(super) struct Answer {
    pub content: Content,
    pub page: Option<PluginPage>,
}

pub(super) enum Content {
    Text(String),
    Picture { path: PathBuf, w: f64, h: f64 },
}

pub(super) async fn receive(
    receiver: async_channel::Receiver<Response>,
    paged: bool,
    index: u32,
    cx: &gpui::AsyncWindowContext,
) -> Option<Answer> {
    let reply = receiver.recv().await.ok()?;
    if !reply.ok || reply.message.get("op").and_then(Json::as_str) != Some("preview") {
        return None;
    }
    cx.background_executor()
        .spawn(async move { parse(reply.message, paged, index) })
        .await
}

fn parse(reply: Json, paged: bool, index: u32) -> Option<Answer> {
    let mut page = if paged {
        let total = protocol::preview_total(&reply).ok()?.unwrap_or(1);
        if index >= total {
            return None;
        }
        Some(PluginPage {
            index,
            total,
            picture: None,
        })
    } else {
        None
    };
    if let Some(text) = reply.get("text").and_then(Json::as_str) {
        return Some(Answer {
            content: Content::Text(text.to_owned()),
            page,
        });
    }
    let png = reply.get("png").and_then(Json::as_str)?;
    if !png.starts_with('/') {
        return None;
    }
    let mut path = flea::bytename::exact(png);
    if let Some(page) = page.as_mut() {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(flea::oflags::O_NOFOLLOW | flea::oflags::O_NONBLOCK)
            .open(&path)
            .ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
        page.picture = Some(Arc::new(file));
    }
    let number = |key| {
        reply
            .get(key)
            .and_then(Json::as_f64)
            .filter(|size| *size > 0.)
    };
    let (w, h) = match (number("width"), number("height")) {
        (Some(w), Some(h)) => (w, h),
        _ => {
            let header = imagesize::header(&path)?;
            (f64::from(header.width), f64::from(header.height))
        }
    };
    Some(Answer {
        content: Content::Picture { path, w, h },
        page,
    })
}
