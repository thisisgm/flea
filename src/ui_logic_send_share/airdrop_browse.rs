//! Device identity comes from the CLI's scoped discovery result.
use super::airdrop::{event, field};
use crate::jsondoc::Json;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub phone: bool,
}

pub fn browse_line(line: &str) -> Option<Peer> {
    let doc = event(line, "peer")?;
    let id = field(&doc, "id");
    let name = field(&doc, "name");
    if !is_peer(id) || name.is_empty() {
        return None;
    }
    let model = field(&doc, "model").to_ascii_lowercase();
    let phone = doc.get("phone").and_then(Json::as_bool) == Some(true)
        || ["iphone", "ipad", "ipod"]
            .iter()
            .any(|prefix| model.starts_with(prefix));
    Some(Peer {
        id: id.to_ascii_lowercase(),
        name: name.into(),
        phone,
    })
}

pub fn is_peer(id: &str) -> bool {
    let hex = |text: &str| text.bytes().all(|byte| byte.is_ascii_hexdigit());
    id.len() == 17
        && id.split(':').count() == 6
        && id.split(':').all(|part| part.len() == 2 && hex(part))
}
