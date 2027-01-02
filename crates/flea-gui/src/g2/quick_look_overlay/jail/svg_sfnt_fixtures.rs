//! Minimal synthetic TrueType/CFF SFNT and TTC builders for SVG font fallback unit tests.

#[derive(Clone, Copy)]
pub(super) enum OutlineFixture {
    ValidTrueType,
    Empty,
    Truncated12ByteGlyf,
}

#[derive(Clone, Copy)]
pub(super) enum AdvanceFixture {
    Fixed,
    CompressedFixed,
    Proportional,
}

pub(in super::super) struct SyntheticFace {
    pub(super) cmap: Vec<u8>,
    pub(super) os2: Option<Vec<u8>>,
    pub(super) head_len: usize,
    pub(super) num_glyphs: u16,
    pub(super) outlines: OutlineFixture,
    pub(super) advances: AdvanceFixture,
}

impl SyntheticFace {
    pub(in super::super) fn valid_latin() -> Self {
        Self {
            cmap: wrap_cmaps(&[(3, 1, &format4_latin_sub(false))]),
            os2: Some(build_os2(0, 2, 0x0000_0001)),
            head_len: 54,
            num_glyphs: 64,
            outlines: OutlineFixture::ValidTrueType,
            advances: AdvanceFixture::Fixed,
        }
    }

    pub(in super::super) fn proportional_latin() -> Self {
        Self {
            advances: AdvanceFixture::Proportional,
            ..Self::valid_latin()
        }
    }

    pub(super) fn compressed_fixed_latin() -> Self {
        Self {
            advances: AdvanceFixture::CompressedFixed,
            ..Self::valid_latin()
        }
    }

    pub(super) fn valid_latin_with_pua() -> Self {
        Self {
            cmap: wrap_cmaps(&[(3, 1, &format4_latin_sub(true))]),
            num_glyphs: 80,
            ..Self::valid_latin()
        }
    }

    pub(in super::super) fn truncated_12byte_glyf() -> Self {
        Self {
            outlines: OutlineFixture::Truncated12ByteGlyf,
            ..Self::valid_latin()
        }
    }

    pub(in super::super) fn space_collides_with_a() -> Self {
        // Maps space (0x20) to glyph 12 (same as 'A'), leaving 62 unique IDs across 63 characters.
        let sub = format4_segments_sub(&[
            (0x20, 0x20, 12),
            (0x30, 0x39, 2),
            (0x41, 0x5A, 12),
            (0x61, 0x7A, 38),
        ]);
        Self {
            cmap: wrap_cmaps(&[(3, 1, &sub)]),
            ..Self::valid_latin()
        }
    }

    pub(in super::super) fn partial_without_m() -> Self {
        let sub = format4_segments_sub(&[(0x20, 0x20, 1), (0x78, 0x78, 2)]);
        Self {
            cmap: wrap_cmaps(&[(3, 1, &sub)]),
            ..Self::valid_latin()
        }
    }

    pub(in super::super) fn many_to_one_format13() -> Self {
        Self {
            cmap: wrap_cmaps(&[(3, 10, &format13_sub(0x20, 0x7E, 1))]),
            ..Self::valid_latin()
        }
    }

    pub(super) fn many_to_one_format4() -> Self {
        let count = (0x7E - 0x20 + 1) as usize;
        let total = (16 + 16 + count * 2) as u16;
        let mut sub = Vec::with_capacity(usize::from(total));
        for w in [
            4u16, total, 0, 4, 2, 0, 0, 0x7E, 0xFFFF, 0, 0x20, 0xFFFF, 0, 1, 4, 0,
        ] {
            sub.extend_from_slice(&w.to_be_bytes());
        }
        for _ in 0..count {
            sub.extend_from_slice(&1u16.to_be_bytes());
        }
        Self {
            cmap: wrap_cmaps(&[(3, 1, &sub)]),
            ..Self::valid_latin()
        }
    }

    pub(in super::super) fn symbolic_os2() -> Self {
        Self {
            os2: Some(build_os2(0x0C03, 5, 0x8000_0001)),
            ..Self::valid_latin()
        }
    }

    pub(in super::super) fn build_ttf(&self) -> Vec<u8> {
        pack_sfnt([0, 1, 0, 0], &self.ttf_tables())
    }

    /// Builds an otherwise valid TrueType SFNT with an extra non-overlapping duplicate `post` tag.
    pub(super) fn build_ttf_with_duplicate_tag(&self) -> Vec<u8> {
        let mut tables = self.ttf_tables();
        let post = tables
            .iter()
            .find(|(tag, _)| tag == b"post")
            .map(|(_, data)| data.clone())
            .expect("post table");
        tables.push((*b"post", post));
        pack_sfnt([0, 1, 0, 0], &tables)
    }

    /// Builds an `OTTO` OpenType SFNT carrying only a minimal CFF or CFF2 header with no charstrings.
    pub(in super::super) fn build_header_only_cff(&self, cff2: bool) -> Vec<u8> {
        let (head, mut maxp, _, _) = self.core_tables();
        maxp.truncate(6);
        maxp[0..4].copy_from_slice(&0x0000_5000u32.to_be_bytes());
        let (hhea, hmtx, post) = self.metric_tables();
        let (tag, payload) = if cff2 {
            (*b"CFF2", vec![2, 0, 5, 0, 0])
        } else {
            (*b"CFF ", vec![1, 0, 4, 1])
        };
        let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
            (tag, payload),
            (*b"cmap", self.cmap.clone()),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"maxp", maxp),
            (*b"name", build_test_name_table("NeutralHeaderCff")),
            (*b"post", post),
        ];
        if let Some(os2) = &self.os2 {
            tables.push((*b"OS/2", os2.clone()));
        }
        pack_sfnt(*b"OTTO", &tables)
    }

    pub(super) fn ttf_tables(&self) -> Vec<([u8; 4], Vec<u8>)> {
        let (head, maxp, loca, glyf) = self.core_tables();
        let (hhea, hmtx, post) = self.metric_tables();
        let mut tables = vec![
            (*b"cmap", self.cmap.clone()),
            (*b"glyf", glyf),
            (*b"head", head),
            (*b"hhea", hhea),
            (*b"hmtx", hmtx),
            (*b"loca", loca),
            (*b"maxp", maxp),
            (*b"name", build_test_name_table("NeutralSynthetic")),
            (*b"post", post),
        ];
        if let Some(os2) = &self.os2 {
            tables.push((*b"OS/2", os2.clone()));
        }
        tables
    }

    pub(super) fn metric_tables(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        let num_hmetrics = match self.advances {
            AdvanceFixture::CompressedFixed => 1,
            AdvanceFixture::Fixed | AdvanceFixture::Proportional => self.num_glyphs,
        };
        hhea[34..36].copy_from_slice(&num_hmetrics.to_be_bytes());
        let trailing_lsb = usize::from(self.num_glyphs - num_hmetrics) * 2;
        let mut hmtx = Vec::with_capacity(usize::from(num_hmetrics) * 4 + trailing_lsb);
        for gid in 0..num_hmetrics {
            let adv: u16 = match self.advances {
                AdvanceFixture::Fixed | AdvanceFixture::CompressedFixed => 600,
                // GID 46 = 'i' (38 + 8), GID 24 = 'M' (12 + 12) in `format4_latin_sub`.
                AdvanceFixture::Proportional if gid == 46 => 300,
                AdvanceFixture::Proportional if gid == 24 => 900,
                AdvanceFixture::Proportional => 600,
            };
            hmtx.extend_from_slice(&adv.to_be_bytes());
            hmtx.extend_from_slice(&[0, 0]);
        }
        hmtx.resize(hmtx.len() + trailing_lsb, 0);
        let mut post = vec![0u8; 32];
        post[0..4].copy_from_slice(&0x0003_0000u32.to_be_bytes());
        (hhea, hmtx, post)
    }

    pub(super) fn core_tables(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>) {
        let mut head = vec![0u8; self.head_len];
        if head.len() >= 54 {
            head[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
            head[12..16].copy_from_slice(&0x5F0F_3CF5u32.to_be_bytes());
            for (at, v) in [(18, 1000u16), (40, 600), (42, 800), (50, 1)] {
                head[at..at + 2].copy_from_slice(&v.to_be_bytes());
            }
        }
        let mut maxp = vec![0u8; 32];
        maxp[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        for (at, v) in [(4, self.num_glyphs), (6, 3), (8, 1)] {
            maxp[at..at + 2].copy_from_slice(&v.to_be_bytes());
        }

        let valid_glyph = valid_triangle_glyph();
        let mut stub_glyph = [0u8; 12];
        stub_glyph[0..2].copy_from_slice(&1i16.to_be_bytes());

        let mut glyf = Vec::new();
        let mut loca = Vec::with_capacity((self.num_glyphs as usize + 1) * 4);
        for gid in 0..self.num_glyphs {
            loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
            match self.outlines {
                OutlineFixture::Empty => {}
                OutlineFixture::Truncated12ByteGlyf if gid != 0 => {
                    glyf.extend_from_slice(&stub_glyph);
                }
                OutlineFixture::ValidTrueType if gid >= 2 => {
                    glyf.extend_from_slice(&valid_glyph);
                }
                _ => {}
            }
        }
        loca.extend_from_slice(&(glyf.len() as u32).to_be_bytes());
        if glyf.is_empty() {
            glyf.extend_from_slice(&[0u8; 12]);
        }
        (head, maxp, loca, glyf)
    }
}

/// Minimal spec-valid 3-point TrueType triangle glyph `(50, 0) -> (250, 0) -> (150, 200)` padded to 4 bytes.
fn valid_triangle_glyph() -> [u8; 24] {
    let mut g = [0u8; 24];
    for (at, val) in [(0, 1i16), (2, 50), (6, 250), (8, 200), (10, 2)] {
        g[at..at + 2].copy_from_slice(&val.to_be_bytes());
    }
    g[14..21].copy_from_slice(&[0x33, 0x33, 0x27, 50, 200, 100, 200]);
    g
}

pub(super) fn push_u16s(out: &mut Vec<u8>, words: &[u16]) {
    for &w in words {
        out.extend_from_slice(&w.to_be_bytes());
    }
}

pub(super) fn push_u32s(out: &mut Vec<u8>, words: &[u32]) {
    for &w in words {
        out.extend_from_slice(&w.to_be_bytes());
    }
}

pub(super) fn build_test_name_table(family: &str) -> Vec<u8> {
    let entries: [(u16, &str); 4] = [(1, family), (2, "Regular"), (4, family), (6, family)];
    let header_len = 6 + entries.len() * 12;
    let mut out = Vec::with_capacity(header_len + 128);
    let mut strings = Vec::new();
    push_u16s(&mut out, &[0, entries.len() as u16, header_len as u16]);
    for (nid, text) in entries {
        let start = strings.len() as u16;
        for u in text.encode_utf16() {
            strings.extend_from_slice(&u.to_be_bytes());
        }
        push_u16s(
            &mut out,
            &[3, 1, 0x0409, nid, (strings.len() as u16) - start, start],
        );
    }
    out.extend_from_slice(&strings);
    out
}

fn build_os2(family_class: u16, panose0: u8, cp1: u32) -> Vec<u8> {
    let mut os2 = vec![0u8; 96];
    os2[0..2].copy_from_slice(&3u16.to_be_bytes());
    os2[30..32].copy_from_slice(&family_class.to_be_bytes());
    os2[32] = panose0;
    os2[78..82].copy_from_slice(&cp1.to_be_bytes());
    os2
}

pub(super) fn format4_latin_sub(with_pua: bool) -> Vec<u8> {
    let mut segs = vec![
        (0x20, 0x20, 1u16),
        (0x30, 0x39, 2),
        (0x41, 0x5A, 12),
        (0x61, 0x7A, 38),
    ];
    if with_pua {
        segs.push((0xE000, 0xE00F, 64));
    }
    format4_segments_sub(&segs)
}

pub(super) fn format4_segments_sub(segs: &[(u16, u16, u16)]) -> Vec<u8> {
    let seg_count = (segs.len() + 1) as u16;
    let seg_x2 = seg_count * 2;
    let total = 16 + seg_x2 as usize * 4;
    let mut sub = Vec::with_capacity(total);
    push_u16s(&mut sub, &[4, total as u16, 0, seg_x2, 2, 0, 0]);
    for &(_, end, _) in segs {
        push_u16s(&mut sub, &[end]);
    }
    push_u16s(&mut sub, &[0xFFFF, 0]);
    for &(start, _, _) in segs {
        push_u16s(&mut sub, &[start]);
    }
    push_u16s(&mut sub, &[0xFFFF]);
    for &(start, _, first_gid) in segs {
        push_u16s(&mut sub, &[first_gid.wrapping_sub(start)]);
    }
    push_u16s(&mut sub, &[1]);
    sub.resize(sub.len() + usize::from(seg_count) * 2, 0);
    sub
}

pub(super) fn format12_sub(groups: &[(u32, u32, u32)]) -> Vec<u8> {
    let len = (16 + groups.len() * 12) as u32;
    let mut sub = Vec::with_capacity(len as usize);
    push_u16s(&mut sub, &[12, 0]);
    push_u32s(&mut sub, &[len, 0, groups.len() as u32]);
    for &(start, end, gid) in groups {
        push_u32s(&mut sub, &[start, end, gid]);
    }
    sub
}

pub(super) fn format13_sub(start: u32, end: u32, gid: u32) -> Vec<u8> {
    let mut sub = Vec::with_capacity(28);
    push_u16s(&mut sub, &[13, 0]);
    push_u32s(&mut sub, &[28, 0, 1, start, end, gid]);
    sub
}

pub(super) fn wrap_cmaps(entries: &[(u16, u16, &[u8])]) -> Vec<u8> {
    let header_len = 4 + entries.len() * 8;
    let mut cmap =
        Vec::with_capacity(header_len + entries.iter().map(|e| e.2.len()).sum::<usize>());
    push_u16s(&mut cmap, &[0, entries.len() as u16]);
    let mut offset = header_len;
    for &(platform, encoding, sub) in entries {
        push_u16s(&mut cmap, &[platform, encoding]);
        push_u32s(&mut cmap, &[offset as u32]);
        offset += sub.len();
    }
    for &(_, _, sub) in entries {
        cmap.extend_from_slice(sub);
    }
    cmap
}

pub(super) fn pack_sfnt(sfnt_version: [u8; 4], tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut sorted = tables.to_vec();
    sorted.sort_by_key(|(tag, _)| *tag);
    let mut out = sfnt_version.to_vec();
    push_u16s(&mut out, &[sorted.len() as u16, 0, 0, 0]);
    out.resize(12 + sorted.len() * 16, 0);
    for (i, (tag, data)) in sorted.iter().enumerate() {
        let offset = out.len() as u32;
        out.extend_from_slice(data);
        out.resize((out.len() + 3) & !3, 0);
        let rec = &mut out[12 + i * 16..12 + (i + 1) * 16];
        rec[0..4].copy_from_slice(tag);
        rec[8..12].copy_from_slice(&offset.to_be_bytes());
        rec[12..16].copy_from_slice(&(data.len() as u32).to_be_bytes());
    }
    out
}
