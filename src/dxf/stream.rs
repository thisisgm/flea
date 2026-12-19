use super::{DxfError, MAX_GROUPS, MAX_INPUT_BYTES};

const BIN_CRLF: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\0";
const BIN_LF: &[u8] = b"AutoCAD Binary DXF\n\x1a\0";

fn ascii_line(data: &[u8], pos: usize, limit: usize) -> Option<(&[u8], usize)> {
    if pos >= limit {
        return None;
    }
    let line = &data[pos..limit];
    match line.iter().position(|&b| b == b'\n') {
        Some(i) => Some((&line[..i], pos + i + 1)),
        None if limit == data.len() => Some((line, limit)),
        None => None,
    }
}

fn cut_line(data: &[u8], pos: usize) -> (&[u8], usize) {
    match data[pos..].iter().position(|&b| b == b'\n') {
        Some(i) => (&data[pos..pos + i], pos + i + 1),
        None => (&data[pos..], data.len()),
    }
}

fn magic_pair(data: &[u8], pos: usize, limit: usize) -> Option<(i32, &[u8], usize)> {
    let (code_line, p1) = ascii_line(data, pos, limit)?;
    let code = std::str::from_utf8(code_line.trim_ascii())
        .ok()?
        .parse::<i32>()
        .ok()?;
    let (val_line, p2) = ascii_line(data, p1, limit)?;
    Some((code, val_line.trim_ascii(), p2))
}

pub(super) fn is_dxf_magic(bytes: &[u8]) -> bool {
    if bytes.starts_with(BIN_CRLF) || bytes.starts_with(BIN_LF) {
        return true;
    }
    let data = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let limit = data.len().min(4096);
    let mut pos = 0;
    while let Some((code, val, next)) = magic_pair(data, pos, limit) {
        pos = next;
        if code == 999 {
            continue;
        }
        if code != 0 {
            return false;
        }
        return val.eq_ignore_ascii_case(b"SECTION")
            || val.eq_ignore_ascii_case(b"HEADER")
            || val.eq_ignore_ascii_case(b"TABLES")
            || val.eq_ignore_ascii_case(b"BLOCKS")
            || val.eq_ignore_ascii_case(b"ENTITIES");
    }
    false
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Val<'a> {
    Str(&'a [u8]),
    F64(f64),
    I64(i64),
    Bool(bool),
    Bytes(&'a [u8]),
}

impl<'a> Val<'a> {
    pub(super) fn as_str(&self) -> Option<&'a str> {
        match self {
            Val::Str(b) => std::str::from_utf8(b).ok().map(str::trim),
            Val::Bytes(b) => std::str::from_utf8(b).ok(),
            _ => None,
        }
    }

    pub(super) fn as_f64(&self) -> Option<f64> {
        match self {
            Val::F64(v) => Some(*v),
            Val::I64(v) => Some(*v as f64),
            Val::Str(b) => std::str::from_utf8(b).ok()?.trim().parse().ok(),
            _ => None,
        }
    }

    pub(super) fn as_i64(&self) -> Option<i64> {
        match self {
            Val::I64(v) => Some(*v),
            Val::Bool(v) => Some(if *v { 1 } else { 0 }),
            Val::F64(v) => Some(*v as i64),
            Val::Str(b) => std::str::from_utf8(b).ok()?.trim().parse().ok(),
            Val::Bytes(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Pair<'a> {
    pub(super) code: i32,
    pub(super) val: Val<'a>,
}

impl<'a> Pair<'a> {
    pub(super) fn as_str(&self) -> Option<&'a str> {
        self.val.as_str()
    }
}
pub(super) struct PairStream<'a> {
    data: &'a [u8],
    pos: usize,
    binary: bool,
    wide: bool,
    groups: usize,
}

fn exact<'a>(data: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], DxfError> {
    let end = pos.checked_add(n).ok_or(DxfError::Malformed)?;
    let s = data.get(*pos..end).ok_or(DxfError::Malformed)?;
    *pos = end;
    Ok(s)
}

fn arr<const N: usize>(data: &[u8], pos: &mut usize) -> Result<[u8; N], DxfError> {
    let mut out = [0u8; N];
    out.copy_from_slice(exact(data, pos, N)?);
    Ok(out)
}

fn bin_kind(code: i32) -> u8 {
    match code {
        310..=319 | 1004 => 6,
        0..=9 | 100 | 102 | 105 | 300..=309 | 320..=369 | 390..=399 | 410..=419 | 430..=439
        | 470..=481 | 999 | 1000..=1009 => 0,
        10..=59 | 110..=149 | 210..=239 | 460..=469 | 1010..=1059 => 1,
        60..=79 | 170..=179 | 270..=289 | 370..=389 | 400..=409 | 1060..=1070 => 2,
        90..=99 | 420..=429 | 440..=459 | 1071 => 3,
        160..=169 => 4,
        290..=299 => 5,
        _ => 0,
    }
}

impl<'a> PairStream<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Result<Self, DxfError> {
        if bytes.len() > MAX_INPUT_BYTES {
            return Err(DxfError::TooLarge);
        }
        if !is_dxf_magic(bytes) {
            return Err(DxfError::NotDxf);
        }
        if bytes.starts_with(BIN_CRLF) || bytes.starts_with(BIN_LF) {
            let pos = if bytes.starts_with(BIN_CRLF) { BIN_CRLF.len() } else { BIN_LF.len() };
            let wide = bytes.get(pos + 1).is_some_and(|&b| b == 0);
            Ok(Self { data: bytes, pos, binary: true, wide, groups: 0 })
        } else {
            let pos = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { 3 } else { 0 };
            Ok(Self { data: bytes, pos, binary: false, wide: false, groups: 0 })
        }
    }

    pub(super) fn next_pair(&mut self) -> Result<Option<Pair<'a>>, DxfError> {
        let data = self.data;
        if self.pos >= data.len() {
            return Ok(None);
        }
        if self.groups >= MAX_GROUPS {
            return Err(DxfError::LimitExceeded);
        }
        self.groups += 1;
        let pair = if self.binary {
            self.binary_pair()?
        } else {
            let (line, next) = cut_line(data, self.pos);
            let code = std::str::from_utf8(line.trim_ascii())
                .ok()
                .and_then(|s| s.parse::<i32>().ok())
                .ok_or(DxfError::Malformed)?;
            self.pos = next;
            if self.pos >= data.len() {
                return Err(DxfError::Malformed);
            }
            let (val, next2) = cut_line(data, self.pos);
            if val.contains(&0) {
                return Err(DxfError::Malformed);
            }
            self.pos = next2;
            Pair { code, val: Val::Str(val.trim_ascii()) }
        };
        if pair.code == 0 && pair.as_str().is_some_and(|s| s.eq_ignore_ascii_case("EOF")) {
            self.pos = data.len();
        }
        Ok(Some(pair))
    }

    fn binary_pair(&mut self) -> Result<Pair<'a>, DxfError> {
        let data = self.data;
        let code = if self.wide {
            i16::from_le_bytes(arr::<2>(data, &mut self.pos)?) as i32
        } else {
            let code = arr::<1>(data, &mut self.pos)?[0];
            if code == 0xff {
                i32::from(u16::from_le_bytes(arr::<2>(data, &mut self.pos)?))
            } else {
                i32::from(code)
            }
        };
        let val = match bin_kind(code) {
            0 => {
                let rel = data[self.pos..]
                    .iter()
                    .position(|&b| b == 0)
                    .ok_or(DxfError::Malformed)?;
                let s = &data[self.pos..self.pos + rel];
                self.pos += rel + 1;
                Val::Str(s.trim_ascii())
            }
            1 => Val::F64(f64::from_le_bytes(arr::<8>(data, &mut self.pos)?)),
            2 => Val::I64(i64::from(i16::from_le_bytes(arr::<2>(data, &mut self.pos)?))),
            3 => Val::I64(i64::from(i32::from_le_bytes(arr::<4>(data, &mut self.pos)?))),
            4 => Val::I64(i64::from_le_bytes(arr::<8>(data, &mut self.pos)?)),
            5 => Val::Bool(arr::<1>(data, &mut self.pos)?[0] != 0),
            _ => {
                let len = usize::from(arr::<1>(data, &mut self.pos)?[0]);
                Val::Bytes(exact(data, &mut self.pos, len)?)
            }
        };
        Ok(Pair { code, val })
    }
}

pub(super) struct Cursor<'a> {
    stream: PairStream<'a>,
    pending: Option<Pair<'a>>,
}
impl<'a> Cursor<'a> {
    pub(super) fn new(bytes: &'a [u8]) -> Result<Self, DxfError> {
        Ok(Self { stream: PairStream::new(bytes)?, pending: None })
    }

    pub(super) fn next(&mut self) -> Result<Option<Pair<'a>>, DxfError> {
        if let Some(pair) = self.pending.take() {
            Ok(Some(pair))
        } else {
            self.stream.next_pair()
        }
    }

    pub(super) fn peek(&mut self) -> Result<Option<Pair<'a>>, DxfError> {
        if self.pending.is_none() {
            self.pending = self.stream.next_pair()?;
        }
        Ok(self.pending)
    }
}
pub(super) fn collect_props<'a>(cur: &mut Cursor<'a>) -> Result<Vec<Pair<'a>>, DxfError> {
    let mut props = Vec::new();
    while let Some(p) = cur.peek()? {
        if p.code == 0 {
            break;
        }
        let _ = cur.next()?;
        props.push(p);
    }
    Ok(props)
}
