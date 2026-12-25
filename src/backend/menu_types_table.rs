// A mime.cache as update-mime-database lays it out, holding only the three glob lists a name is looked up in.
use std::collections::BTreeMap;

// A glob, its type, and whether only this spelling matches. Sample rows: ("*.c", "text/x-csrc", false).
type Glob<'a> = (&'a str, &'a str, bool);

pub fn table(globs: &[Glob]) -> Vec<u8> {
    let mut out = Table(vec![0; 40]);
    out.0[1] = 1;
    out.0[3] = 2;
    let (mut literals, mut suffixes, mut patterns) = (Vec::new(), Vec::new(), Vec::new());
    for (glob, mime, exact) in globs {
        let (mime, flags) = (out.text(mime), 50 | u32::from(*exact) << 8);
        let rest = glob.strip_prefix('*').unwrap_or(glob);
        if rest.contains(['*', '?', '[']) {
            patterns.push([out.text(glob), mime, flags]);
        } else if rest.len() < glob.len() {
            suffixes.push((rest.chars().rev().map(u32::from).collect(), mime, flags));
        } else {
            literals.push((*glob, [out.text(glob), mime, flags]));
        }
    }
    literals.sort_unstable();
    let literals: Vec<_> = literals.into_iter().map(|(_, row)| row).collect();
    out.counted(12, &literals);
    out.counted(20, &patterns);
    let (count, first) = out.nodes(suffixes);
    let head = out.0.len() as u32;
    out.numbers(&[count, first]);
    out.point(16, head);
    out.0
}

struct Table(Vec<u8>);

impl Table {
    fn text(&mut self, text: &str) -> u32 {
        let at = self.0.len();
        self.0.extend(text.bytes().chain([0]));
        at as u32
    }

    fn numbers(&mut self, numbers: &[u32]) {
        self.0
            .extend(numbers.iter().flat_map(|number| number.to_be_bytes()));
    }

    fn point(&mut self, header: usize, at: u32) {
        self.0[header..header + 4].copy_from_slice(&at.to_be_bytes());
    }

    fn counted(&mut self, header: usize, rows: &[[u32; 3]]) {
        self.point(header, self.0.len() as u32);
        self.numbers(&[rows.len() as u32]);
        self.numbers(rows.as_flattened());
    }

    fn nodes(&mut self, globs: Vec<(Vec<u32>, u32, u32)>) -> (u32, u32) {
        let mut rows = Vec::new();
        let mut below: BTreeMap<u32, Vec<_>> = BTreeMap::new();
        for (letters, mime, flags) in globs {
            match letters.split_first() {
                None => rows.push([0, mime, flags]),
                Some((letter, rest)) => {
                    let glob = (rest.to_vec(), mime, flags);
                    below.entry(*letter).or_default().push(glob);
                }
            }
        }
        for (letter, globs) in below {
            let (count, first) = self.nodes(globs);
            rows.push([letter, count, first]);
        }
        let at = self.0.len() as u32;
        self.numbers(rows.as_flattened());
        (rows.len() as u32, at)
    }
}
