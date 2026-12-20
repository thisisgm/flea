use super::color::Ink;
use super::stream::{collect_props, Cursor, Pair};
use super::DxfError;
use std::collections::HashMap;

struct Layer {
    ink: Ink,
    visible: bool,
}

#[derive(Default)]
pub(super) struct Tables {
    layers: HashMap<String, Layer>,
    max_name_len: usize,
}

impl Tables {
    pub(super) fn insert(&mut self, mut name: String, ink: Ink, visible: bool) {
        name.make_ascii_uppercase();
        self.max_name_len = self.max_name_len.max(name.len());
        self.layers.insert(name, Layer { ink, visible });
    }

    // Entity layer names are normalized at parse time, before INSERT expansion.
    pub(super) fn layer_style(&self, name: &str) -> (bool, Ink) {
        if name.len() > self.max_name_len {
            return (true, Ink::Aci7);
        }
        self.layers
            .get(name)
            .map_or((true, Ink::Aci7), |layer| (layer.visible, layer.ink))
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Var {
    #[default]
    None,
    ExtMin,
    ExtMax,
    LimMin,
    LimMax,
}

#[derive(Default)]
pub(super) struct HeaderExtents {
    var: Var,
    ext: [Option<[f64; 2]>; 2],
    lim: [Option<[f64; 2]>; 2],
}

impl HeaderExtents {
    pub(super) fn feed(&mut self, p: &Pair<'_>) {
        if p.code == 9 {
            let name = p.as_str().unwrap_or("");
            self.var = if name.eq_ignore_ascii_case("$EXTMIN") {
                Var::ExtMin
            } else if name.eq_ignore_ascii_case("$EXTMAX") {
                Var::ExtMax
            } else if name.eq_ignore_ascii_case("$LIMMIN") {
                Var::LimMin
            } else if name.eq_ignore_ascii_case("$LIMMAX") {
                Var::LimMax
            } else {
                Var::None
            };
            return;
        }
        if p.code != 10 && p.code != 20 {
            return;
        }
        let Some(value) = p.val.as_f64() else {
            return;
        };
        let slot = match self.var {
            Var::None => return,
            Var::ExtMin => &mut self.ext[0],
            Var::ExtMax => &mut self.ext[1],
            Var::LimMin => &mut self.lim[0],
            Var::LimMax => &mut self.lim[1],
        };
        let arr = slot.get_or_insert([0.0, 0.0]);
        if p.code == 10 {
            arr[0] = value;
        } else {
            arr[1] = value;
        }
    }

    pub(super) fn extent(&self) -> Option<(f64, f64)> {
        let (min, max) = if let (Some(a), Some(b)) = (self.ext[0], self.ext[1]) {
            (a, b)
        } else if let (Some(a), Some(b)) = (self.lim[0], self.lim[1]) {
            (a, b)
        } else {
            return None;
        };
        let w = max[0] - min[0];
        let h = max[1] - min[1];
        (w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0).then_some((w, h))
    }
}

pub(super) fn parse_tables_section(
    cur: &mut Cursor<'_>,
    tables: &mut Tables,
) -> Result<(), DxfError> {
    loop {
        let Some(p) = cur.next()? else {
            return Err(DxfError::Malformed);
        };
        if p.code != 0 {
            continue;
        }
        let Some(name) = p.as_str() else {
            continue;
        };
        if name.eq_ignore_ascii_case("ENDSEC") {
            return Ok(());
        }
        if !name.eq_ignore_ascii_case("LAYER") {
            continue;
        }
        let props = collect_props(cur)?;
        if let Some((name, ink, visible)) = layer_from(&props) {
            tables.insert(name, ink, visible);
        }
    }
}

fn layer_from(props: &[Pair<'_>]) -> Option<(String, Ink, bool)> {
    let mut name = None;
    let mut aci = None;
    let mut true_color = None;
    let mut flags = 0i64;
    for p in props {
        match p.code {
            2 => name = p.as_str().map(str::to_string),
            62 => aci = p.val.as_i64(),
            420 => {
                true_color = p
                    .val
                    .as_i64()
                    .map(|v| (v as u32) & 0x00FF_FFFF)
            }
            70 => flags = p.val.as_i64().unwrap_or(0),
            _ => {}
        }
    }
    let name = name?;
    let (off, magnitude) = match aci {
        Some(v) if v < 0 => (true, v.unsigned_abs()),
        Some(v) => (false, v.unsigned_abs()),
        None => (false, 7),
    };
    let ink = if let Some(v) = true_color {
        Ink::TrueColor(v)
    } else if (1..=255).contains(&magnitude) {
        Ink::from_aci(magnitude as u8)
    } else {
        Ink::Aci7
    };
    let visible = !off && (flags & 0x01) == 0;
    Some((name, ink, visible))
}
