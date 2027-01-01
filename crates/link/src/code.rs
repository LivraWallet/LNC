use reed_solomon::{Decoder, Encoder};

pub const SIDE: usize = 22;
pub const CONTENT: usize = 21;
pub(crate) const INNER: usize = 18;
pub(crate) const EDGE: usize = 2;
const DATA: usize = CONTENT + 3;
const REPAIR: usize = 16;
const TOTAL: usize = DATA + REPAIR;
const VERSION: u8 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    pub kind: u8,
    pub index: u8,
    pub total: u8,
    pub tag: u8,
    pub content: [u8; CONTENT],
}

pub struct Collected {
    pub kind: u8,
    pub count: usize,
    pub total: usize,
    pub bytes: Option<Vec<u8>>,
}

pub fn collect(parts: &[Part]) -> Option<Collected> {
    let last = parts.last()?;
    let total = usize::from(last.total);
    let mut found = vec![None; total];
    for part in parts.iter().filter(|part| (part.kind, part.total, part.tag) == (last.kind, last.total, last.tag)) {
        found[usize::from(part.index)] = Some(part.content);
    }
    let count = found.iter().flatten().count();
    let bytes = (count == total).then(|| found.into_iter().flatten().flatten().collect());
    Some(Collected { kind: last.kind, count, total, bytes })
}

pub type Tiles = [[bool; SIDE]; SIDE];
pub(crate) type Inner = [[bool; INNER]; INNER];

fn cells() -> impl Iterator<Item = (usize, usize)> {
    let last = INNER - 1;
    (0..INNER).flat_map(|row| (0..INNER).map(move |column| (row, column))).filter(move |(row, column)| !((*row == 0 || *row == last) && (*column == 0 || *column == last)))
}

fn mask(position: usize) -> u8 {
    (position as u8).wrapping_mul(167).wrapping_add(91).rotate_left(3)
}

impl Part {
    pub fn to_bytes(&self) -> [u8; DATA] {
        let mut bytes = [0; DATA];
        bytes[0] = VERSION << 4 | self.index;
        bytes[1] = self.kind << 4 | self.total;
        bytes[2] = self.tag;
        bytes[3..].copy_from_slice(&self.content);
        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let bytes: [u8; DATA] = bytes.try_into().ok()?;
        let (index, kind, total) = (bytes[0] & 15, bytes[1] >> 4, bytes[1] & 15);
        (bytes[0] >> 4 == VERSION && total > 0 && index < total).then(|| {
            let mut content = [0; CONTENT];
            content.copy_from_slice(&bytes[3..]);
            Self { kind, index, total, tag: bytes[2], content }
        })
    }
}

pub fn draw(part: &Part) -> Tiles {
    let coded = Encoder::new(REPAIR).encode(&part.to_bytes());
    let mut tiles = [[false; SIDE]; SIDE];
    for (place, row) in tiles.iter_mut().enumerate() {
        for (column, tile) in row.iter_mut().enumerate() {
            *tile = [place, column].iter().any(|at| *at == 0 || *at == SIDE - 1);
        }
    }
    let last = EDGE + INNER - 1;
    for (row, column) in [(EDGE, EDGE), (EDGE, last), (last, EDGE)] {
        tiles[row][column] = true;
    }
    for (bit, (row, column)) in cells().enumerate() {
        let byte = coded.get(bit / 8).copied().unwrap_or_default() ^ mask(bit / 8);
        tiles[EDGE + row][EDGE + column] = byte >> (7 - bit % 8) & 1 == 1;
    }
    tiles
}

fn turned(inner: &Inner) -> Inner {
    let mut next = [[false; INNER]; INNER];
    for (row, line) in inner.iter().enumerate() {
        for (column, tile) in line.iter().enumerate() {
            next[column][INNER - 1 - row] = *tile;
        }
    }
    next
}

fn decode(inner: &Inner) -> Option<Part> {
    let mut coded = [0u8; TOTAL];
    for (bit, (row, column)) in cells().enumerate() {
        coded[bit / 8] |= u8::from(inner[row][column]) << (7 - bit % 8);
    }
    for (position, byte) in coded.iter_mut().enumerate() {
        *byte ^= mask(position);
    }
    let fixed = Decoder::new(REPAIR).correct(&coded, None).ok()?;
    Part::from_bytes(fixed.data())
}

fn upright(inner: &Inner) -> usize {
    let last = INNER - 1;
    [(0, 0), (0, last), (last, 0)].iter().filter(|(row, column)| inner[*row][*column]).count() + usize::from(!inner[last][last])
}

pub(crate) fn understand(inner: Inner) -> Option<Part> {
    let mut ways = [inner; 4];
    for way in 1..4 {
        ways[way] = turned(&ways[way - 1]);
    }
    ways.sort_by_key(|way| std::cmp::Reverse(upright(way)));
    ways.iter().find_map(decode)
}
