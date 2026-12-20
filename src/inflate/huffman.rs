use super::Result;

pub(super) struct Bits<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) bit: usize,
}

impl Bits<'_> {
    pub(super) fn get(&mut self, count: usize) -> Result<usize> {
        if self.bit.checked_add(count).is_none_or(|end| end > self.bytes.len() * 8) {
            return Err("truncated compressed stream".into());
        }
        let mut value = 0;
        for shift in 0..count {
            value |= usize::from((self.bytes[self.bit / 8] >> (self.bit % 8)) & 1) << shift;
            self.bit += 1;
        }
        Ok(value)
    }
}

pub(super) struct Huffman {
    count: [usize; 16],
    symbols: Vec<usize>,
}

impl Huffman {
    fn new(lengths: &[usize]) -> Result<Self> {
        let mut count = [0; 16];
        for &len in lengths {
            if len > 15 {
                return Err("invalid Huffman length".into());
            }
            count[len] += 1;
        }
        count[0] = 0;
        let mut left = 1isize;
        for &n in &count[1..] {
            left = (left << 1) - n as isize;
            if left < 0 {
                return Err("oversubscribed Huffman tree".into());
            }
        }
        let mut symbols = Vec::new();
        for len in 1..=15 {
            for (symbol, &n) in lengths.iter().enumerate() {
                if n == len {
                    symbols.push(symbol);
                }
            }
        }
        Ok(Self { count, symbols })
    }

    pub(super) fn decode(&self, bits: &mut Bits<'_>) -> Result<usize> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for len in 1..=15 {
            code = (code << 1) | bits.get(1)?;
            if code >= first && code - first < self.count[len] {
                return Ok(self.symbols[index + code - first]);
            }
            index += self.count[len];
            first = (first + self.count[len]) << 1;
        }
        Err("invalid Huffman code".into())
    }
}

pub(super) fn trees(bits: &mut Bits<'_>, fixed: bool) -> Result<(Huffman, Huffman)> {
    if fixed {
        let lengths: Vec<usize> = (0..288)
            .map(|i| match i {
                0..=143 => 8,
                144..=255 => 9,
                256..=279 => 7,
                _ => 8,
            })
            .collect();
        return Ok((Huffman::new(&lengths)?, Huffman::new(&[5; 32])?));
    }
    let nl = bits.get(5)? + 257;
    let nd = bits.get(5)? + 1;
    let nc = bits.get(4)? + 4;
    if nl > 286 {
        return Err("invalid deflate tree size".into());
    }
    const ORDER: [usize; 19] = [16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15];
    let mut code = [0; 19];
    for &i in &ORDER[..nc] {
        code[i] = bits.get(3)?;
    }
    let code = Huffman::new(&code)?;
    let mut lengths = Vec::new();
    while lengths.len() < nl + nd {
        let symbol = code.decode(bits)?;
        let (n, value) = match symbol {
            0..=15 => (1, symbol),
            16 => (
                bits.get(2)? + 3,
                *lengths.last().ok_or("Huffman repeat has no predecessor")?,
            ),
            17 => (bits.get(3)? + 3, 0),
            18 => (bits.get(7)? + 11, 0),
            _ => return Err("invalid Huffman repeat".into()),
        };
        if lengths.len() + n > nl + nd {
            return Err("Huffman repeat exceeds tree".into());
        }
        lengths.resize(lengths.len() + n, value);
    }
    if lengths[256] == 0 {
        return Err("deflate tree has no end marker".into());
    }
    Ok((Huffman::new(&lengths[..nl])?, Huffman::new(&lengths[nl..])?))
}
