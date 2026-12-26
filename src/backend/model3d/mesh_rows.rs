use super::{amf, xml, Result, Triangle};
use std::collections::BTreeMap;

// Rows up to the first bad one, whose error waits: a mesh nobody uses is never refused.
pub(super) struct List<T> {
    pub items: Vec<T>,
    pub count: usize,
    error: Option<String>,
}

// The lists of one document, by the node that held the rows.
pub(super) type Lists<T> = BTreeMap<usize, List<T>>;

impl<T> List<T> {
    pub fn complete(&self) -> Result<()> {
        self.error.clone().map_or(Ok(()), Err)
    }
}

fn add<T>(lists: &mut Lists<T>, holder: usize, row: Result<T>) {
    let list = lists.entry(holder).or_insert_with(|| List {
        items: Vec::new(),
        count: 0,
        error: None,
    });
    list.count += 1;
    if list.error.is_none() {
        match row {
            Ok(row) => list.items.push(row),
            Err(error) => list.error = Some(error),
        }
    }
}

// Sample input: <model><vertices><vertex x="0" y="0" z="0"/></vertices><triangles/></model>, holder "triangles".
pub(super) fn read<V>(
    bytes: &[u8],
    budget: &mut xml::Budget,
    holder: &str,
    vertex: fn(&xml::Document, usize, f64) -> Result<V>,
    mut triangle: impl FnMut(&xml::Document, usize) -> Result<Triangle>,
) -> Result<(xml::Document, Lists<V>, Lists<Triangle>)> {
    let (mut points, mut faces) = (Lists::new(), Lists::new());
    let mut unit = None;
    let rows = [("vertices", "vertex"), (holder, "triangle")];
    let doc = xml::parse_rows(super::text(bytes)?, budget, &rows, &mut |doc, holder, i| {
        if doc.nodes[i].name == "triangle" {
            return add(&mut faces, holder, triangle(doc, i));
        }
        // The caller refuses an unknown unit.
        let unit = *unit.get_or_insert_with(|| {
            amf::scale(doc.nodes[doc.root].attr("unit").unwrap_or("")).unwrap_or(1.)
        });
        add(&mut points, holder, vertex(doc, i, unit))
    })?;
    Ok((doc, points, faces))
}
