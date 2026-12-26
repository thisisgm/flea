//! The `fuzzyjump` request and `fuzzyjumped` reply between GUI and backend.
use flea::{json::escape, jsondoc::Json};

/// One decoded `fuzzyjumped` reply before staleness against the pane's active request is checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub id: u64,
    pub query: String,
    pub listing: usize,
    pub total: usize,
    pub rows: Option<Vec<usize>>,
    pub best: Option<usize>,
}

/// Classification of one backend stdout line for the jump controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Other,
    Stale,
    Answer(Answer),
}

/// One `fuzzyjump` request line for the backend.
pub fn request(id: u64, query: &str) -> String {
    format!(
        "{{\"c\":\"fuzzyjump\",\"query\":\"{}\",\"id\":{id}}}\n",
        escape(query)
    )
}

fn as_u64(value: Option<&Json>, key: &str) -> Result<u64, String> {
    match value {
        Some(Json::Num(n)) if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => n
            .parse::<u64>()
            .map_err(|_| format!("{key} must be an unsigned integer")),
        _ => Err(format!("{key} must be an unsigned integer")),
    }
}

fn as_usize(value: Option<&Json>, key: &str) -> Result<usize, String> {
    usize::try_from(as_u64(value, key)?).map_err(|_| format!("{key} must fit an index"))
}

fn as_rows(value: Option<&Json>, total: usize) -> Result<Option<Vec<usize>>, String> {
    match value {
        Some(Json::Null) => Ok(None),
        Some(Json::Arr(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let row = as_usize(Some(item), "rows")?;
                if row >= total {
                    return Err(format!("rows names a row past the listing's {total}"));
                }
                if out.last().is_some_and(|&prev| prev >= row) {
                    return Err("rows must ascend without repeats".into());
                }
                out.push(row);
            }
            Ok(Some(out))
        }
        _ => Err("rows must be an array or null".into()),
    }
}

/// Parse one backend line against the oldest awaited jump request id.
pub fn read(line: &str, oldest: Option<u64>) -> Result<Line, String> {
    if !line.contains("\"fuzzyjumped\"") {
        return Ok(Line::Other);
    }
    let doc =
        flea::jsondoc::parse(line).map_err(|_| "fuzzyjumped must be valid json".to_owned())?;
    if doc.get("t").and_then(Json::as_str) != Some("fuzzyjumped") {
        return Ok(Line::Other);
    }
    let id = as_u64(doc.get("id"), "id")?;
    if oldest.is_none_or(|min_id| id < min_id) {
        return Ok(Line::Stale);
    }
    let query = doc
        .get("query")
        .and_then(Json::as_str)
        .ok_or_else(|| "query must be a string".to_owned())?
        .to_owned();
    let total = as_usize(doc.get("n"), "n")?;
    let listing = as_usize(doc.get("listing"), "listing")?;
    let rows = as_rows(doc.get("rows"), total)?;
    if query.is_empty() != rows.is_none() {
        return Err("an empty query answers null rows and only it does".into());
    }
    let best = match doc.get("best") {
        None | Some(Json::Null) => None,
        some => {
            let at = as_usize(some, "best")?;
            if rows.as_ref().is_none_or(|rows| at >= rows.len()) {
                return Err("best must index into rows".into());
            }
            Some(at)
        }
    };
    Ok(Line::Answer(Answer {
        id,
        query,
        listing,
        total,
        rows,
        best,
    }))
}
