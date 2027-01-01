use crate::chains::Format;
use bech32::{segwit, Hrp};

pub fn of_address(format: &Format, address: &str) -> Option<Vec<u8>> {
    if let Ok((prefix, version, program)) = segwit::decode(address) {
        let number = version.to_u8();
        let code = if number == 0 { 0 } else { 0x50 + number };
        return (prefix.as_str().eq_ignore_ascii_case(format.segwit)).then(|| [&[code, program.len() as u8], program.as_slice()].concat());
    }
    let bytes = bs58::decode(address).with_check(None).into_vec().ok()?;
    let (version, hash) = bytes.split_first()?;
    if hash.len() != 20 {
        return None;
    }
    if *version == format.key {
        return Some([&[0x76, 0xa9, 20], hash, &[0x88, 0xac]].concat());
    }
    (*version == format.script).then(|| [&[0xa9, 20], hash, &[0x87]].concat())
}

pub fn to_address(format: &Format, script: &[u8]) -> Option<String> {
    let legacy = |version: u8, hash: &[u8]| Some(bs58::encode([&[version], hash].concat()).with_check().into_string());
    match script {
        [0x76, 0xa9, 20, hash @ .., 0x88, 0xac] if hash.len() == 20 => legacy(format.key, hash),
        [0xa9, 20, hash @ .., 0x87] if hash.len() == 20 => legacy(format.script, hash),
        [code @ (0 | 0x51..=0x60), length, program @ ..] if program.len() == usize::from(*length) => {
            let version = bech32::Fe32::try_from(if *code == 0 { 0 } else { code - 0x50 }).ok()?;
            segwit::encode(Hrp::parse(format.segwit).ok()?, version, program).ok()
        }
        _ => None,
    }
}

pub struct Input {
    pub tx: [u8; 32],
    pub position: u32,
}

pub struct Output {
    pub value: u64,
    pub script: Vec<u8>,
}

pub struct Transaction {
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn fixed<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.take(N)?.try_into().ok()
    }

    fn count(&mut self) -> Option<usize> {
        let [first] = self.fixed()?;
        let value = match first {
            253 => u64::from(u16::from_le_bytes(self.fixed()?)),
            254 => u64::from(u32::from_le_bytes(self.fixed()?)),
            255 => u64::from_le_bytes(self.fixed()?),
            _ => u64::from(first),
        };
        usize::try_from(value).ok()
    }

    fn list<T>(&mut self, read: impl Fn(&mut Self) -> Option<T>) -> Option<Vec<T>> {
        let count = self.count()?;
        (count <= self.0.len()).then(|| (0..count).map(|_| read(self)).collect())?
    }
}

pub fn parse(raw: &[u8]) -> Option<Transaction> {
    let mut reader = Reader(raw);
    reader.take(4)?;
    if matches!(reader.0, [0, flag, ..] if *flag != 0) {
        reader.take(2)?;
    }
    let inputs = reader.list(|reader| {
        let tx = reader.fixed()?;
        let position = u32::from_le_bytes(reader.fixed()?);
        let length = reader.count()?;
        reader.take(length)?;
        reader.take(4)?;
        Some(Input { tx, position })
    })?;
    let outputs = reader.list(|reader| {
        let value = u64::from_le_bytes(reader.fixed()?);
        let length = reader.count()?;
        Some(Output { value, script: reader.take(length)?.to_vec() })
    })?;
    Some(Transaction { inputs, outputs })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BITCOIN: Format = Format { segwit: "bc", key: 0, script: 5 };

    #[test]
    fn scripts_and_addresses_match_the_published_examples() {
        for (address, script) in [
            ("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4", "0014751e76e8199196d454941c45d1b3a323f1433bd6"),
            ("bc1p0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7vqzk5jj0", "512079be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798"),
            ("1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2", "76a91477bff20c60e522dfaa3350c39b030a5d004e839a88ac"),
            ("3J98t1WpEZ73CNmQviecrnyiWrnqRhWNLy", "a914b472a266d0bd89c13706a4132ccfb16f7c3b9fcb87"),
        ] {
            assert_eq!(hex::encode(of_address(&BITCOIN, address).unwrap()), script);
            assert_eq!(to_address(&BITCOIN, &hex::decode(script).unwrap()).unwrap(), address);
        }
        assert!(of_address(&BITCOIN, "ltc1qw508d6qejxtdg4y5r3zarvary0c5xw7kgmn4n9").is_none());
        assert!(of_address(&BITCOIN, "1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN3").is_none());
        assert!(to_address(&BITCOIN, &[0x6a, 1, 2]).is_none());
    }

    #[test]
    fn the_first_bitcoin_transaction_is_understood() {
        let raw = "01000000010000000000000000000000000000000000000000000000000000000000000000ffffffff4d04ffff001d0104455468652054696d65732030332f4a616e2f32303039204368616e63656c6c6f72206f6e206272696e6b206f66207365636f6e64206261696c6f757420666f722062616e6b73ffffffff0100f2052a01000000434104678afdb0fe5548271967f1a67130b7105cd6a828e03909a67962e0ea1f61deb649f6bc3f4cef38c4f35504e51ec112de5c384df7ba0b8d578a4c702b6bf11d5fac00000000";
        let parsed = parse(&hex::decode(raw).unwrap()).unwrap();
        assert_eq!((parsed.inputs.len(), parsed.outputs.len(), parsed.outputs[0].value), (1, 1, 5_000_000_000));
        assert!(parse(&[1, 0, 0]).is_none());
        assert!(parse(&[1, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255]).is_none());
    }
}
