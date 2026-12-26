use super::Result;

const MAX_XML_BYTES: usize = 64 * 1024 * 1024;
const MAX_XML_NODES: usize = 1_000_000;
const MAX_XML_DEPTH: usize = 64;
const MAX_XML_ATTRIBUTES: usize = 64;
const MAX_XML_NAME_BYTES: usize = 256;
const MAX_ENTITY_BYTES: usize = 16;
pub(super) use super::xml_budget::Budget;

pub(in crate::backend) struct Node {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<usize>,
}

pub(in crate::backend) struct Document {
    pub nodes: Vec<Node>,
    pub root: usize,
}

impl Node {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .binary_search_by(|(key, _)| key.as_str().cmp(name))
            .ok()
            .map(|i| self.attrs[i].1.as_str())
            .or_else(|| {
                self.attrs
                    .iter()
                    .find(|(k, _)| local(k) == name)
                    .map(|(_, v)| v.as_str())
            })
    }

    pub fn number(&self, name: &str) -> Result<f64> {
        super::number(
            self.attr(name)
                .ok_or_else(|| format!("missing XML attribute {name}"))?,
        )
    }
    pub fn index(&self, name: &str) -> Result<u32> {
        self.attr(name)
            .ok_or("missing XML index")?
            .parse()
            .map_err(|_| "invalid XML index".into())
    }
}

impl Document {
    pub fn children<'a>(&'a self, node: usize, name: &'a str) -> impl Iterator<Item = usize> + 'a {
        self.nodes[node]
            .children
            .iter()
            .copied()
            .filter(move |&i| self.nodes[i].name == name)
    }

    pub fn child(&self, node: usize, name: &str) -> Option<usize> {
        self.children(node, name).next()
    }

    pub fn value(&self, node: usize, name: &str) -> Result<f64> {
        super::number(
            self.nodes[self.child(node, name).ok_or("missing XML coordinate")?]
                .text
                .trim(),
        )
    }
}

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn decoded(source: &str, budget: &mut Budget) -> Result<String> {
    let mut out = String::new();
    let mut left = source;
    while let Some(at) = left.find('&') {
        budget.push(&mut out, &left[..at])?;
        left = &left[at + 1..];
        let end = left
            .find(';')
            .filter(|&i| i <= MAX_ENTITY_BYTES)
            .ok_or("invalid XML entity")?;
        let entity = &left[..end];
        let c = match entity {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let n = if let Some(hex) = entity.strip_prefix("#x") {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    entity.strip_prefix('#').and_then(|n| n.parse().ok())
                };
                n.and_then(char::from_u32)
                    .filter(|c| *c == '\t' || *c == '\n' || *c == '\r' || !c.is_control())
                    .ok_or("unsupported XML entity")?
            }
        };
        let mut utf8 = [0; 4];
        budget.push(&mut out, c.encode_utf8(&mut utf8))?;
        left = &left[end + 1..];
    }
    budget.push(&mut out, left)?;
    Ok(out)
}

fn name(source: &str) -> bool {
    !source.is_empty()
        && source.len() <= MAX_XML_NAME_BYTES
        && source
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b':'))
}

// Sample input: <model unit="millimeter"><metadata name="Application">Slicer &amp; tools</metadata></model>.
pub(in crate::backend) fn parse(source: &str) -> Result<Document> {
    parse_bounded(source, &mut Budget::unlimited())
}

pub(super) fn parse_bounded(source: &str, budget: &mut Budget) -> Result<Document> {
    parse_rows(source, budget, &[], &mut |_, _, _| ())
}

// Reads one closed row: the document so far, the node that holds the row, and the row itself.
pub(super) type ReadRow<'a> = &'a mut dyn FnMut(&Document, usize, usize);

// Rows are (holder, element) names; each is read when it closes and leaves no node and no charge behind.
// Sample input: <model><resources><object id='1'/></resources><build/></model>.
pub(super) fn parse_rows(
    source: &str,
    budget: &mut Budget,
    rows: &[(&str, &str)],
    read: ReadRow<'_>,
) -> Result<Document> {
    let bound = if rows.is_empty() {
        MAX_XML_BYTES
    } else {
        super::MAX_EXPANDED
    };
    if source.len() > bound {
        return Err("XML exceeds its bound".into());
    }
    if source
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
    {
        return Err("XML contains control characters".into());
    }
    let mut doc = Document {
        nodes: Vec::new(),
        root: 0,
    };
    let mut stack: Vec<(usize, String)> = Vec::new();
    // The open row, the node that holds it and the budget from before it.
    let mut row: Option<(usize, usize, usize)> = None;
    let mut close_row = |doc: &mut Document, holder, i, budget: &mut Budget, before| {
        read(doc, holder, i);
        doc.nodes.truncate(i);
        budget.remaining = before;
    };
    let mut at = usize::from(source.starts_with('\u{feff}')) * 3;
    while at < source.len() {
        let left = &source[at..];
        let nodes = &mut doc.nodes;
        if !left.starts_with('<') {
            let end = left.find('<').unwrap_or(left.len());
            let value = decoded(&left[..end], budget)?;
            if let Some(&(i, _)) = stack.last() {
                budget.push(&mut nodes[i].text, &value)?
            } else if !value.trim().is_empty() {
                return Err("text outside XML root".into());
            }
            budget.release_string(&value);
            at += end;
            continue;
        }
        if let Some(body) = left.strip_prefix("<!--") {
            let end = body.find("-->").ok_or("truncated XML comment")?;
            if body[..end].contains("--") {
                return Err("invalid XML comment".into());
            }
            at += 4 + end + 3;
            continue;
        }
        if let Some(body) = left.strip_prefix("<![CDATA[") {
            let end = body.find("]]>").ok_or("truncated XML CDATA")?;
            let i = stack.last().ok_or("CDATA outside XML root")?.0;
            budget.push(&mut nodes[i].text, &body[..end])?;
            at += 9 + end + 3;
            continue;
        }
        if left.starts_with("<?") {
            let end = left.find("?>").ok_or("truncated XML declaration")?;
            at += end + 2;
            continue;
        }
        if left.starts_with("<!") {
            return Err("XML declarations and external entities are refused".into());
        }
        let mut quoted = None;
        let end = left
            .char_indices()
            .skip(1)
            .find_map(|(i, c)| {
                if quoted == Some(c) {
                    quoted = None
                } else if quoted.is_none() && matches!(c, '\'' | '"') {
                    quoted = Some(c)
                } else if quoted.is_none() && c == '>' {
                    return Some(i);
                }
                None
            })
            .ok_or("truncated XML tag")?;
        let tag = left[1..end].trim();
        at += end + 1;
        if let Some(close) = tag.strip_prefix('/') {
            let (i, opened) = stack.pop().ok_or("unexpected XML closing tag")?;
            budget.release_string(&opened);
            if close.trim() != opened {
                return Err("mismatched XML closing tag".into());
            }
            if let Some((_, holder, before)) = row.take_if(|(open, ..)| *open == i) {
                close_row(&mut doc, holder, i, budget, before)
            }
            continue;
        }
        let empty = tag.ends_with('/');
        let tag = if empty {
            tag[..tag.len() - 1].trim_end()
        } else {
            tag
        };
        let split = tag.find(char::is_whitespace).unwrap_or(tag.len());
        let tag_name = &tag[..split];
        if !name(tag_name) {
            return Err("invalid XML tag name".into());
        }
        let before = budget.remaining;
        budget.node(nodes)?;
        let mut attrs: Vec<(String, String)> = Vec::new();
        let mut rest = tag[split..].trim_start();
        while !rest.is_empty() {
            let equals = rest.find('=').ok_or("missing XML attribute value")?;
            let key = rest[..equals].trim_end();
            if attrs.len() >= MAX_XML_ATTRIBUTES {
                return Err("XML attribute count exceeds its bound".into());
            }
            if !name(key) {
                return Err("invalid XML attribute".into());
            }
            let offset = match attrs.binary_search_by(|(name, _)| name.as_str().cmp(key)) {
                Ok(_) => return Err("duplicate XML attribute".into()),
                Err(offset) => offset,
            };
            budget.attribute(&mut attrs)?;
            rest = rest[equals + 1..].trim_start();
            let quote = rest
                .chars()
                .next()
                .filter(|c| matches!(c, '\'' | '"'))
                .ok_or("unquoted XML attribute")?;
            rest = &rest[1..];
            let end = rest.find(quote).ok_or("truncated XML attribute")?;
            if rest[..end].contains('<') {
                return Err("invalid XML attribute contents".into());
            }
            attrs.insert(
                offset,
                (budget.string(key)?, decoded(&rest[..end], budget)?),
            );
            rest = &rest[end + 1..];
            if !rest.is_empty() && !rest.starts_with(char::is_whitespace) {
                return Err("missing XML attribute separator".into());
            }
            rest = rest.trim_start();
        }
        if nodes.len() >= MAX_XML_NODES || stack.len() >= MAX_XML_DEPTH {
            return Err("XML structure exceeds its bound".into());
        }
        let i = nodes.len();
        nodes.push(Node {
            name: budget.string(local(tag_name))?,
            attrs,
            text: String::new(),
            children: Vec::new(),
        });
        if let Some(&(parent, _)) = stack.last() {
            // A row inside a row belongs to the outer one.
            if row.is_none() && rows.contains(&(&nodes[parent].name, &nodes[i].name)) {
                row = Some((i, parent, before))
            } else {
                budget.child(&nodes[parent].children)?;
                nodes[parent].children.push(i)
            }
        } else if i > 0 {
            return Err("multiple XML roots".into());
        }
        if !empty {
            stack.push((i, budget.string(tag_name)?))
        } else if let Some((_, holder, before)) = row.take_if(|(open, ..)| *open == i) {
            close_row(&mut doc, holder, i, budget, before)
        }
    }
    if !stack.is_empty() {
        return Err("truncated XML document".into());
    }
    if doc.nodes.is_empty() {
        return Err("empty XML document".into());
    }
    Ok(doc)
}
