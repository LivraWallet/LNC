mod core;
mod electrum;
mod esplora;
mod ethereum;
mod http;
mod monero;
mod script;
pub mod seal;

use crate::chains::{Chain, Family};
use crate::state::{Node, Software};
use livra_link::message::Grant;
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

pub const MOST_PATHS: usize = 25;
const PLAIN: &str = "tcp://";
const SEALED: &str = ":50002";
const OLD: u64 = 12 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Unreachable,
    Unknown,
    Syncing,
    NotAllowed,
    Invalid,
    Unsupported,
    Unproven(seal::Print),
}

impl Trouble {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unreachable | Self::Unproven(_) => "node_unreachable",
            Self::Unknown => "node_unknown",
            Self::Syncing => "node_syncing",
            Self::NotAllowed => "node_not_allowed",
            Self::Invalid | Self::Unsupported => "invalid_request",
        }
    }
}

pub type Outcome<T> = Result<T, Trouble>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Health {
    pub chain: &'static Chain,
    pub height: u64,
    pub syncing: bool,
}

pub fn publishes(method: &str) -> bool {
    matches!(method, "send" | "eth_sendRawTransaction" | "send_raw_transaction")
}

pub fn result(value: Value) -> Value {
    json!({ "result": value })
}

fn hexadecimal(text: &str, most: usize) -> bool {
    !text.is_empty() && text.len() <= most && text.len().is_multiple_of(2) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn outdated(chain: &Chain, time: u64) -> bool {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |passed| passed.as_secs());
    chain.public && time + OLD < now
}

pub fn examine(software: Software, address: &str) -> Outcome<Health> {
    match software {
        Software::Ethereum => ethereum::examine(address),
        Software::Electrum => electrum::examine(address),
        Software::Esplora => esplora::examine(address),
        Software::Core => core::examine(address),
        Software::Monero => monero::examine(address),
    }
}

pub fn ask(node: &Node, grant: Grant, method: &str, params: &[Value]) -> Outcome<Value> {
    if publishes(method) && grant != Grant::Full {
        return Err(Trouble::NotAllowed);
    }
    let chain = node.chain().ok_or(Trouble::Unknown)?;
    match node.software {
        Software::Ethereum => ethereum::ask(&node.address, method, params),
        Software::Electrum => electrum::ask(&node.address, chain, method, params),
        Software::Esplora => esplora::ask(&node.address, method, params),
        Software::Core => core::ask(&node.address, method, params),
        Software::Monero => monero::ask(&node.address, method, params),
    }
}

pub fn read(node: &Node, path: &str) -> Outcome<Option<String>> {
    let Some(Chain { family: Family::Coin { format, .. }, .. }) = node.chain() else { return Err(Trouble::Invalid) };
    if !esplora::served(path) {
        return Err(Trouble::Invalid);
    }
    match node.software {
        Software::Electrum => electrum::read(&node.address, format, path),
        Software::Esplora => esplora::read(&node.address, path),
        Software::Core => core::read(&node.address, path),
        Software::Ethereum | Software::Monero => Err(Trouble::Invalid),
    }
}

pub fn pass(node: &Node, route: &str, body: &[u8]) -> Outcome<Vec<u8>> {
    if node.software == Software::Monero { monero::pass(&node.address, route, body) } else { Err(Trouble::Invalid) }
}

pub const LIKELY: [(Software, &str); 12] = [
    (Software::Ethereum, "http://127.0.0.1:8545"),
    (Software::Electrum, "127.0.0.1:50001"),
    (Software::Electrum, "127.0.0.1:50011"),
    (Software::Electrum, "127.0.0.1:60401"),
    (Software::Electrum, "127.0.0.1:60601"),
    (Software::Esplora, "http://127.0.0.1:3000"),
    (Software::Esplora, "http://127.0.0.1:3002"),
    (Software::Esplora, "http://127.0.0.1:3006/api"),
    (Software::Esplora, "http://127.0.0.1:4080/api"),
    (Software::Monero, "http://127.0.0.1:18081"),
    (Software::Monero, "http://127.0.0.1:18089"),
    (Software::Ethereum, "http://127.0.0.1:8547"),
];

pub fn recognize(chain: &Chain, typed: &str) -> Option<(Software, String)> {
    let typed = typed.trim().trim_end_matches('/');
    let web = typed.starts_with("http://") || typed.starts_with("https://");
    if typed.is_empty() || typed.chars().any(|letter| letter.is_whitespace() || letter.is_control()) {
        return None;
    }
    match chain.family {
        Family::Evm(_) | Family::Monero => {
            let software = if chain.family == Family::Monero { Software::Monero } else { Software::Ethereum };
            Some((software, if web { typed.to_string() } else { format!("http://{typed}") }))
        }
        Family::Coin { .. } if web => Some((Software::Esplora, typed.to_string())),
        Family::Coin { .. } => {
            let (sealed, bare) = match typed.strip_prefix(seal::SCHEME) {
                Some(bare) => (true, bare),
                None => (typed.ends_with(SEALED) && !typed.starts_with(PLAIN), typed.strip_prefix(PLAIN).unwrap_or(typed)),
            };
            let (place, print) = bare.split_once('#').map_or((bare, String::new()), |(place, print)| (place, format!("#{print}")));
            let port = if sealed { SEALED } else { ":50001" };
            let place = if place.rsplit_once(':').is_some_and(|(_, port)| port.parse::<u16>().is_ok()) { place.to_string() } else { format!("{place}{port}") };
            let whole = if sealed { format!("{}{place}{print}", seal::SCHEME) } else { place };
            let clean = !bare.contains('/') && if sealed { seal::parted(&whole).is_some() } else { print.is_empty() };
            clean.then_some((Software::Electrum, whole))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chains::CHAINS;

    #[test]
    fn typed_addresses_become_the_right_software() {
        let [ethereum, bitcoin, _, monero, ..] = &CHAINS;
        let read = |chain, typed| recognize(chain, typed);
        assert_eq!(read(ethereum, " 10.0.0.4:8545/ "), Some((Software::Ethereum, "http://10.0.0.4:8545".into())));
        assert_eq!(read(monero, "http://node:18089"), Some((Software::Monero, "http://node:18089".into())));
        assert_eq!(read(bitcoin, "umbrel.local"), Some((Software::Electrum, "umbrel.local:50001".into())));
        assert_eq!(read(bitcoin, "tcp://umbrel.local:50002"), Some((Software::Electrum, "umbrel.local:50002".into())));
        assert_eq!(read(bitcoin, "https://mempool.lan/api"), Some((Software::Esplora, "https://mempool.lan/api".into())));
        assert_eq!(read(bitcoin, "ssl://umbrel.local"), Some((Software::Electrum, "ssl://umbrel.local:50002".into())));
        assert_eq!(read(bitcoin, "umbrel.local:50002"), Some((Software::Electrum, "ssl://umbrel.local:50002".into())));
        assert_eq!(read(bitcoin, "ssl://umbrel.local:50002#zz"), None);
        assert_eq!(read(bitcoin, "umbrel.local#00"), None);
        assert_eq!(read(bitcoin, "two words"), None);
        assert_eq!(read(bitcoin, ""), None);
    }

    #[test]
    fn reading_only_never_publishes() {
        for (software, chain, method) in [(Software::Ethereum, 0, "eth_sendRawTransaction"), (Software::Electrum, 1, "send"), (Software::Esplora, 2, "send"), (Software::Core, 1, "send"), (Software::Monero, 3, "send_raw_transaction")] {
            let node = Node { chain: CHAINS[chain].id.into(), software, address: "127.0.0.1:1".into() };
            assert_eq!(ask(&node, Grant::Read, method, &[json!("00")]), Err(Trouble::NotAllowed));
        }
    }
}
