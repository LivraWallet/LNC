use crate::code::{self, Part, Tiles, CONTENT};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const ID: usize = 16;
pub const KEY: usize = 32;
pub const KIND: u8 = 0;
const CHECK: usize = 4;
const LENGTH: usize = ID + KEY + KEY + CHECK;
const PARTS: usize = LENGTH.div_ceil(CONTENT);

#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct Invite {
    pub id: [u8; ID],
    pub key: [u8; KEY],
    pub secret: [u8; KEY],
}

pub struct Gathered {
    pub count: usize,
    pub total: usize,
    pub invite: Option<Invite>,
}

fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

impl Invite {
    fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(LENGTH);
        bytes.extend_from_slice(&self.id);
        bytes.extend_from_slice(&self.key);
        bytes.extend_from_slice(&self.secret);
        let check = digest(&bytes);
        bytes.extend_from_slice(&check[..CHECK]);
        bytes
    }

    fn parse(bytes: &[u8]) -> Option<Self> {
        let (body, check) = bytes.split_at_checked(LENGTH - CHECK)?;
        if digest(body)[..CHECK] != check[..CHECK] {
            return None;
        }
        Some(Self {
            id: body[..ID].try_into().ok()?,
            key: body[ID..ID + KEY].try_into().ok()?,
            secret: body[ID + KEY..].try_into().ok()?,
        })
    }

    pub fn tiles(&self) -> Vec<Tiles> {
        let bytes = self.bytes();
        let tag = digest(&bytes)[0];
        bytes
            .chunks(CONTENT)
            .enumerate()
            .map(|(index, chunk)| {
                let mut content = [0; CONTENT];
                content[..chunk.len()].copy_from_slice(chunk);
                code::draw(&Part { kind: KIND, index: index as u8, total: PARTS as u8, tag, content })
            })
            .collect()
    }
}

pub fn gather(parts: &[Part]) -> Gathered {
    let Some(found) = code::collect(parts).filter(|found| found.kind == KIND) else { return Gathered { count: 0, total: 0, invite: None } };
    let invite = found.bytes.filter(|_| found.total == PARTS).and_then(|bytes| Invite::parse(&bytes));
    Gathered { count: found.count, total: found.total, invite }
}
