use super::{hexadecimal, http, outdated, result, Health, Outcome, Trouble, MOST_PATHS};
use crate::chains;
use serde_json::{json, Value};

const MOST_RAW: usize = 800_000;

pub fn read(address: &str, path: &str) -> Outcome<Option<String>> {
    match http::get(address, path)? {
        (200, body) => String::from_utf8(body).map(Some).map_err(|_| Trouble::Unreachable),
        (404, _) => Ok(None),
        _ => Err(Trouble::Unreachable),
    }
}

pub fn examine(address: &str) -> Outcome<Health> {
    let read = |path: &str| read(address, path)?.map(|text| text.trim().to_string()).ok_or(Trouble::Unreachable);
    let genesis = read("block-height/0")?;
    if !hexadecimal(&genesis, 64) {
        return Err(Trouble::Unreachable);
    }
    let chain = chains::by_genesis(&genesis).ok_or(Trouble::Unknown)?;
    let height = read("blocks/tip/height")?.parse().map_err(|_| Trouble::Unreachable)?;
    let tip: Value = serde_json::from_str(&read(&format!("block/{}", read("blocks/tip/hash")?))?).map_err(|_| Trouble::Unreachable)?;
    Ok(Health { chain, height, syncing: outdated(chain, tip["timestamp"].as_u64().unwrap_or_default()) })
}

fn word(text: &str) -> bool {
    (10..=100).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

pub fn served(path: &str) -> bool {
    path == "blocks" || path.strip_prefix("address/").and_then(|rest| rest.strip_suffix("/txs")).map_or_else(|| allowed(path), word)
}

pub fn allowed(path: &str) -> bool {
    match path.split('/').collect::<Vec<_>>().as_slice() {
        ["block-height", "0"] | ["blocks", "tip", "height"] | ["fee-estimates"] | ["v1", "fees", "recommended"] => true,
        ["address", owner] | ["address", owner, "utxo"] => word(owner),
        ["tx", hash] => hash.len() == 64 && hexadecimal(hash, 64),
        _ => false,
    }
}

pub fn paths(params: &[Value]) -> Outcome<Vec<&str>> {
    let paths: Vec<&str> = params.iter().map(Value::as_str).collect::<Option<_>>().ok_or(Trouble::Invalid)?;
    ((1..=MOST_PATHS).contains(&paths.len()) && paths.iter().all(|path| allowed(path))).then_some(paths).ok_or(Trouble::Invalid)
}

pub fn raw(params: &[Value]) -> Outcome<&str> {
    match params {
        [Value::String(raw)] if hexadecimal(raw, MOST_RAW) => Ok(raw),
        _ => Err(Trouble::Invalid),
    }
}

pub fn ask(address: &str, method: &str, params: &[Value]) -> Outcome<Value> {
    match method {
        "get" => paths(params)?.into_iter().map(|path| read(address, path)).collect::<Outcome<Vec<_>>>().map(|found| result(json!(found))),
        "send" => match http::post(address, "tx", "text/plain", raw(params)?.as_bytes())? {
            (200 | 201, _) => Ok(result(json!(true))),
            (400, body) => Ok(json!({ "error": { "message": String::from_utf8_lossy(&body).chars().take(200).collect::<String>() } })),
            _ => Err(Trouble::Unreachable),
        },
        _ => Err(Trouble::Invalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wallet_paths_reach_the_node() {
        let hash = "a".repeat(64);
        for path in ["block-height/0", "blocks/tip/height", "fee-estimates", "address/bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq/utxo", &format!("tx/{hash}")] {
            assert!(allowed(path), "{path}");
        }
        for path in ["", "address/../tx", "address/bc1q", "tx/zz", "mempool", "v1/fees/recommended?x=1", "address/bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq/txs"] {
            assert!(!allowed(path), "{path}");
        }
        for path in ["blocks", "address/bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq/txs", "blocks/tip/height"] {
            assert!(served(path), "{path}");
        }
        for path in ["mempool", "address/txs", "address/../blocks/txs", "address/bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq/txs/mempool"] {
            assert!(!served(path), "{path}");
        }
        assert!(paths(&vec![json!("fee-estimates"); 26]).is_err());
        assert!(raw(&[json!("0200")]).is_ok());
        assert!(raw(&[json!("020")]).is_err());
    }
}
