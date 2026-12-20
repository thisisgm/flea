use super::color::CadColor;
use super::entities_parse::{parse_entity, point3, prop_str};
use super::stream::{collect_props, Cursor};
use super::tables::Tables;
use super::{DxfError, MAX_BLOCKS, MAX_BLOCK_ENTITIES, MAX_ENTITIES};

#[derive(Clone, Debug, Default)]
pub(super) struct Common {
    pub layer: String,
    pub color: CadColor,
    pub paper: bool,
    pub invisible: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Vertex {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub bulge: f64,
}

#[derive(Clone, Debug)]
pub(super) enum Entity {
    Line { c: Common, a: [f64; 3], b: [f64; 3] },
    LwPolyline {
        c: Common,
        verts: Vec<Vertex>,
        closed: bool,
        elevation: f64,
        extrusion: [f64; 3],
    },
    Polyline {
        c: Common,
        verts: Vec<Vertex>,
        closed: bool,
        extrusion: [f64; 3],
    },
    Circle { c: Common, center: [f64; 2], z: f64, r: f64, extrusion: [f64; 3] },
    Arc {
        c: Common,
        center: [f64; 2],
        z: f64,
        r: f64,
        a0: f64,
        a1: f64,
        extrusion: [f64; 3],
    },
    Ellipse {
        c: Common,
        center: [f64; 3],
        major: [f64; 3],
        extrusion: [f64; 3],
        ratio: f64,
        t0: f64,
        t1: f64,
    },
    Spline {
        c: Common,
        degree: usize,
        knots: Vec<f64>,
        ctrl: Vec<[f64; 3]>,
        weights: Vec<f64>,
        fit: Vec<[f64; 3]>,
    },
    Face { c: Common, pts: [[f64; 3]; 4], extrusion: Option<[f64; 3]> },
    Point { c: Common, p: [f64; 3] },
    Insert {
        c: Common,
        name: String,
        pos: [f64; 3],
        scale: [f64; 3],
        rot: f64,
        cols: u32,
        rows: u32,
        col_space: f64,
        row_space: f64,
        extrusion: [f64; 3],
    },
}

impl Entity {
    pub(super) fn common(&self) -> &Common {
        match self {
            Entity::Line { c, .. }
            | Entity::LwPolyline { c, .. }
            | Entity::Polyline { c, .. }
            | Entity::Circle { c, .. }
            | Entity::Arc { c, .. }
            | Entity::Ellipse { c, .. }
            | Entity::Spline { c, .. }
            | Entity::Face { c, .. }
            | Entity::Point { c, .. }
            | Entity::Insert { c, .. } => c,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Block {
    pub name: String,
    pub base: [f64; 3],
    pub entities: Vec<Entity>,
}

#[derive(Default)]
pub(super) struct Document {
    pub tables: Tables,
    pub blocks: Vec<Block>,
    pub model: Vec<Entity>,
    pub paper: Vec<Entity>,
}

pub(super) fn parse_document(bytes: &[u8]) -> Result<Document, DxfError> {
    let mut cur = Cursor::new(bytes)?;
    let mut doc = Document::default();
    let mut saw_section = false;
    while let Some(p) = cur.next()? {
        if p.code != 0 || !p.as_str().is_some_and(|s| s.eq_ignore_ascii_case("SECTION")) {
            continue;
        }
        saw_section = true;
        let Some(np) = cur.next()? else {
            return Err(DxfError::Malformed);
        };
        if np.code != 2 {
            return Err(DxfError::Malformed);
        }
        let section = np.as_str().unwrap_or("");
        if section.eq_ignore_ascii_case("TABLES") {
            super::tables::parse_tables_section(&mut cur, &mut doc.tables)?;
        } else if section.eq_ignore_ascii_case("BLOCKS") {
            parse_blocks(&mut cur, &mut doc)?;
        } else if section.eq_ignore_ascii_case("ENTITIES") {
            parse_entities(&mut cur, &mut doc)?;
        } else {
            skip_section(&mut cur)?;
        }
    }
    if !saw_section {
        return Err(DxfError::Malformed);
    }
    Ok(doc)
}

fn skip_section(cur: &mut Cursor<'_>) -> Result<(), DxfError> {
    while let Some(p) = cur.next()? {
        if p.code == 0 && p.as_str().is_some_and(|s| s.eq_ignore_ascii_case("ENDSEC")) {
            return Ok(());
        }
    }
    Err(DxfError::Malformed)
}

fn parse_blocks(cur: &mut Cursor<'_>, doc: &mut Document) -> Result<(), DxfError> {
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
        if !name.eq_ignore_ascii_case("BLOCK") {
            continue;
        }
        let props = collect_props(cur)?;
        let mut block = Block {
            name: prop_str(&props, 2).unwrap_or_default().to_ascii_uppercase(),
            base: point3(&props, 10),
            entities: Vec::new(),
        };
        loop {
            let Some(ep) = cur.next()? else {
                return Err(DxfError::Malformed);
            };
            if ep.code != 0 {
                continue;
            }
            let Some(en) = ep.as_str() else {
                continue;
            };
            if en.eq_ignore_ascii_case("ENDBLK") {
                let _ = collect_props(cur)?;
                break;
            }
            if en.eq_ignore_ascii_case("ENDSEC") || en.eq_ignore_ascii_case("BLOCK") {
                return Err(DxfError::Malformed);
            }
            if let Some(entity) = parse_entity(cur, en)? {
                if block.entities.len() >= MAX_BLOCK_ENTITIES {
                    return Err(DxfError::LimitExceeded);
                }
                block.entities.push(entity);
            }
        }
        if doc.blocks.len() >= MAX_BLOCKS {
            return Err(DxfError::LimitExceeded);
        }
        doc.blocks.push(block);
    }
}

fn parse_entities(cur: &mut Cursor<'_>, doc: &mut Document) -> Result<(), DxfError> {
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
        let Some(entity) = parse_entity(cur, name)? else {
            continue;
        };
        if doc.model.len() + doc.paper.len() >= MAX_ENTITIES {
            return Err(DxfError::LimitExceeded);
        }
        let paper = entity.common().paper;
        if paper {
            doc.paper.push(entity);
        } else {
            doc.model.push(entity);
        }
    }
}
