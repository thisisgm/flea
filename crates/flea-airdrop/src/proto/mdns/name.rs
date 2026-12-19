use super::*;

pub(super) fn read_name(bytes: &[u8], mut pos: usize) -> Result<(Name, usize), Error> {
    let mut labels = Vec::new();
    let mut total = 0;
    let mut end = None;
    // Where the current run of labels started: pointers must go before it.
    let mut floor = pos;
    loop {
        let len = *bytes.get(pos).ok_or(Error("truncated name"))? as usize;
        match len {
            0 => {
                return Ok((Name(labels), end.unwrap_or(pos + 1)));
            }
            1..=63 => {
                let label = bytes
                    .get(pos + 1..pos + 1 + len)
                    .ok_or(Error("truncated label"))?;
                total += len + 1;
                if total > 255 {
                    return Err(Error("name too long"));
                }
                labels.push(
                    String::from_utf8(label.to_vec()).map_err(|_| Error("label is not UTF-8"))?,
                );
                pos += 1 + len;
            }
            0xc0..=0xff => {
                let low = *bytes.get(pos + 1).ok_or(Error("truncated pointer"))? as usize;
                let target = (len & 0x3f) << 8 | low;
                if target >= floor {
                    return Err(Error("forward compression pointer"));
                }
                end.get_or_insert(pos + 2);
                pos = target;
                floor = target;
            }
            _ => return Err(Error("bad label type")),
        }
    }
}
