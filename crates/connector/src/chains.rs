#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    pub segwit: &'static str,
    pub key: u8,
    pub script: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Evm(u64),
    Coin { genesis: &'static str, format: Format },
    Monero,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Chain {
    pub id: &'static str,
    pub name: &'static str,
    pub public: bool,
    pub family: Family,
}

pub const MONERO: &str = "monero:mainnet";

pub const CHAINS: [Chain; 7] = [
    Chain { id: "eip155:1", name: "Ethereum", public: true, family: Family::Evm(1) },
    Chain {
        id: "bip122:000000000019d6689c085ae165831e93",
        name: "Bitcoin",
        public: true,
        family: Family::Coin { genesis: "000000000019d6689c085ae165831e934ff763ae46a2a6c172b3f1b60a8ce26f", format: Format { segwit: "bc", key: 0, script: 5 } },
    },
    Chain {
        id: "bip122:12a765e31ffd4059bada1e25190f6e98",
        name: "Litecoin",
        public: true,
        family: Family::Coin { genesis: "12a765e31ffd4059bada1e25190f6e98c99d9714d334efa41a195a7e7e04bfe2", format: Format { segwit: "ltc", key: 48, script: 50 } },
    },
    Chain { id: MONERO, name: "Monero", public: true, family: Family::Monero },
    Chain { id: "eip155:31337", name: "Ethereum (local)", public: false, family: Family::Evm(31337) },
    Chain {
        id: "bip122:0f9188f13cb7b2c71f2a335e3a4fc328",
        name: "Bitcoin (regtest)",
        public: false,
        family: Family::Coin { genesis: "0f9188f13cb7b2c71f2a335e3a4fc328bf5beb436012afca590b1a11466e2206", format: Format { segwit: "bcrt", key: 111, script: 196 } },
    },
    Chain {
        id: "bip122:530827f38f93b43ed12af0b3ad25a288",
        name: "Litecoin (regtest)",
        public: false,
        family: Family::Coin { genesis: "530827f38f93b43ed12af0b3ad25a288dc02ed74d6d7857862df51fc56c416f9", format: Format { segwit: "rltc", key: 111, script: 58 } },
    },
];

pub fn find(id: &str) -> Option<&'static Chain> {
    CHAINS.iter().find(|chain| chain.id == id)
}

pub fn by_evm(number: u64) -> Option<&'static Chain> {
    CHAINS.iter().find(|chain| chain.family == Family::Evm(number))
}

pub fn by_genesis(hash: &str) -> Option<&'static Chain> {
    CHAINS.iter().find(|chain| matches!(chain.family, Family::Coin { genesis, .. } if genesis == hash))
}
