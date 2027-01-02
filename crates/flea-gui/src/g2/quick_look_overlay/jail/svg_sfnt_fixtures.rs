//! Minimal synthetic TrueType/CFF SFNT and TTC builders for SVG font fallback unit tests.

#[derive(Clone, Copy)]
pub(super) enum OutlineFixture {
    ValidTrueType,
    Empty,
    Truncated12ByteGlyf,
}

pub(in super::super) struct SyntheticFace {
    pub(super) cmap: Vec<u8>,
    pub(super) os2: Option<Vec<u8>>,
    pub(super) head_len: usize,
    pub(super) num_glyphs: u16,
    pub(super) outlines: OutlineFixture,
}

impl SyntheticFace {
    pub(in super::super) fn valid_latin() -> Self {
        Self {
            cmap: build_cmap_format4_latin(false),
            os2: Some(build_os2(0, 2, 0x0000_0001)),
            head_len: 54,
            num_glyphs: 64,
            outlines: OutlineFixture::ValidTrueType,
        }
    }

    pub(super) fn valid_latin_with_pua() -> Self {
        Self {
            cmap: build_cmap_format4_latin(true),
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
        let segs = [
            (0x0020, 0x0020, 12u16),
            (0x0030, 0x0039, 2u16),
            (0x0041, 0x005A, 12u16),
            (0x0061, 0x007A, 38u16),
        ];
        Self {
            cmap: build_cmap_format4_segments(&segs),
            ..Self::valid_latin()
        }
    }

    pub(in super::super) fn partial_without_m() -> Self {
        Self {
            cmap: build_cmap_format4_segments(&[(0x20, 0x20, 1), (0x78, 0x78, 2)]),
            ..Self::valid_latin()
        }
    }

    pub(in super::super) fn many_to_one_format13() -> Self {
        Self {
            cmap: build_cmap_format13(0x20, 0x7E, 1),
            ..Self::valid_latin()
        }
    }

    pub(super) fn many_to_one_format4() -> Self {
        let count = (0x7E - 0x20 + 1) as usize;
        let total = (16 + 16 + count * 2) as u16;
        let mut sub = Vec::with_capacity(usize::from(total));
        for w in [
            4u16, total, 0, 4, 2, 0, 0, 0x007E, 0xFFFF, 0, 0x0020, 0xFFFF, 0, 1, 4, 0,
        ] {
            sub.extend_from_slice(&w.to_be_bytes());
        }
        for _ in 0..count {
            sub.extend_from_slice(&1u16.to_be_bytes());
        }
        Self {
            cmap: wrap_cmap(3, 1, &sub),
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

    fn ttf_tables(&self) -> Vec<([u8; 4], Vec<u8>)> {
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

    fn metric_tables(&self) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let mut hhea = vec![0u8; 36];
        hhea[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        hhea[4..6].copy_from_slice(&800i16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&self.num_glyphs.to_be_bytes());
        let mut hmtx = Vec::with_capacity(usize::from(self.num_glyphs) * 4);
        for _ in 0..self.num_glyphs {
            hmtx.extend_from_slice(&[0x02, 0x58, 0, 0]);
        }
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

/// Builds a two-face TTC sharing `glyf`/`loca`/`head`/`hhea`/`hmtx`/`maxp`/`post` across faces with separate `cmap` tables.
pub(super) fn build_two_face_ttc(face0: &SyntheticFace, face1: &SyntheticFace) -> Vec<u8> {
    let (head, maxp, loca, glyf) = face0.core_tables();
    let (hhea, hmtx, post) = face0.metric_tables();
    let num_tables: u16 = 9;
    let face0_off = 20usize;
    let face1_off = face0_off + 12 + usize::from(num_tables) * 16;
    let mut out = Vec::new();
    out.extend_from_slice(b"ttcf");
    for w in [0x0001_0000u32, 2, face0_off as u32, face1_off as u32] {
        out.extend_from_slice(&w.to_be_bytes());
    }
    out.resize(face1_off + 12 + usize::from(num_tables) * 16, 0);

    let mut append = |bytes: &[u8]| -> (u32, u32) {
        let off = out.len() as u32;
        out.extend_from_slice(bytes);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        (off, bytes.len() as u32)
    };
    let shared = [
        (*b"glyf", append(&glyf)),
        (*b"head", append(&head)),
        (*b"hhea", append(&hhea)),
        (*b"hmtx", append(&hmtx)),
        (*b"loca", append(&loca)),
        (*b"maxp", append(&maxp)),
        (*b"name", append(&build_test_name_table("NeutralTTC"))),
        (*b"post", append(&post)),
    ];
    let s_cmap0 = append(&face0.cmap);
    let s_cmap1 = append(&face1.cmap);

    for (face_off, s_cmap) in [(face0_off, s_cmap0), (face1_off, s_cmap1)] {
        out[face_off..face_off + 4].copy_from_slice(&[0, 1, 0, 0]);
        out[face_off + 4..face_off + 6].copy_from_slice(&num_tables.to_be_bytes());
        let mut recs = Vec::with_capacity(9);
        recs.push((*b"cmap", s_cmap));
        recs.extend_from_slice(&shared);
        for (i, (tag, (off, len))) in recs.iter().enumerate() {
            let at = face_off + 12 + i * 16;
            out[at..at + 4].copy_from_slice(tag);
            out[at + 8..at + 12].copy_from_slice(&off.to_be_bytes());
            out[at + 12..at + 16].copy_from_slice(&len.to_be_bytes());
        }
    }
    out
}

fn build_test_name_table(family: &str) -> Vec<u8> {
    let entries: [(u16, &str); 4] = [(1, family), (2, "Regular"), (4, family), (6, family)];
    let header_len = 6 + entries.len() * 12;
    let mut out = Vec::with_capacity(header_len + 128);
    let mut strings = Vec::new();
    for w in [0u16, entries.len() as u16, header_len as u16] {
        out.extend_from_slice(&w.to_be_bytes());
    }
    for (nid, text) in entries {
        let start = strings.len() as u16;
        for u in text.encode_utf16() {
            strings.extend_from_slice(&u.to_be_bytes());
        }
        let len = (strings.len() as u16) - start;
        for w in [3u16, 1, 0x0409, nid, len, start] {
            out.extend_from_slice(&w.to_be_bytes());
        }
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

fn build_cmap_format4_latin(with_pua: bool) -> Vec<u8> {
    let mut segs = vec![
        (0x0020, 0x0020, 1u16),
        (0x0030, 0x0039, 2u16),
        (0x0041, 0x005A, 12u16),
        (0x0061, 0x007A, 38u16),
    ];
    if with_pua {
        segs.push((0xE000, 0xE00F, 64u16));
    }
    build_cmap_format4_segments(&segs)
}

fn build_cmap_format4_segments(segs: &[(u16, u16, u16)]) -> Vec<u8> {
    let seg_count = (segs.len() + 1) as u16;
    let seg_x2 = seg_count * 2;
    let total = 16 + seg_x2 as usize * 4;
    let mut sub = Vec::with_capacity(total);
    for w in [4u16, total as u16, 0, seg_x2, 2, 0, 0] {
        sub.extend_from_slice(&w.to_be_bytes());
    }
    for &(_, end, _) in segs {
        sub.extend_from_slice(&end.to_be_bytes());
    }
    sub.extend_from_slice(&0xFFFFu16.to_be_bytes());
    sub.extend_from_slice(&0u16.to_be_bytes());
    for &(start, _, _) in segs {
        sub.extend_from_slice(&start.to_be_bytes());
    }
    sub.extend_from_slice(&0xFFFFu16.to_be_bytes());
    for &(start, _, first_gid) in segs {
        sub.extend_from_slice(&first_gid.wrapping_sub(start).to_be_bytes());
    }
    sub.extend_from_slice(&1u16.to_be_bytes());
    for _ in 0..seg_count {
        sub.extend_from_slice(&0u16.to_be_bytes());
    }
    wrap_cmap(3, 1, &sub)
}

fn build_cmap_format13(start: u32, end: u32, gid: u32) -> Vec<u8> {
    let mut sub = Vec::new();
    sub.extend_from_slice(&13u16.to_be_bytes());
    sub.extend_from_slice(&0u16.to_be_bytes());
    for w in [28u32, 0, 1, start, end, gid] {
        sub.extend_from_slice(&w.to_be_bytes());
    }
    wrap_cmap(3, 10, &sub)
}

fn wrap_cmap(platform: u16, encoding: u16, sub: &[u8]) -> Vec<u8> {
    let mut cmap = Vec::with_capacity(12 + sub.len());
    for w in [0u16, 1, platform, encoding] {
        cmap.extend_from_slice(&w.to_be_bytes());
    }
    cmap.extend_from_slice(&12u32.to_be_bytes());
    cmap.extend_from_slice(sub);
    cmap
}

fn pack_sfnt(sfnt_version: [u8; 4], tables: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut sorted = tables.to_vec();
    sorted.sort_by_key(|(tag, _)| *tag);
    let count = sorted.len() as u16;
    let mut out = Vec::new();
    out.extend_from_slice(&sfnt_version);
    out.extend_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&[0; 6]);
    out.resize(12 + sorted.len() * 16, 0);
    for (i, (tag, data)) in sorted.iter().enumerate() {
        let offset = out.len() as u32;
        out.extend_from_slice(data);
        while !out.len().is_multiple_of(4) {
            out.push(0);
        }
        let rec = &mut out[12 + i * 16..12 + (i + 1) * 16];
        rec[0..4].copy_from_slice(tag);
        rec[8..12].copy_from_slice(&offset.to_be_bytes());
        rec[12..16].copy_from_slice(&(data.len() as u32).to_be_bytes());
    }
    out
}
