use super::{http, Health, Outcome, Trouble};
use crate::chains::{self, MONERO};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde_json::{json, Value};

const BINARY: [&str; 3] = ["get_blocks.bin", "get_output_distribution.bin", "get_outs.bin"];
const CALLS: [&str; 2] = ["on_get_block_hash", "get_fee_estimate"];
const MOST_CALLS: usize = 20;
const GENESIS: &str = "418015bb9ae982a1975da7d79277c2705727a56894ba0fb246adaabb1f4632e3";

pub fn examine(address: &str) -> Outcome<Health> {
    let read = |body: Value| -> Outcome<Value> {
        let (_, answer) = http::post(address, "json_rpc", "application/json", body.to_string().as_bytes())?;
        serde_json::from_slice::<Value>(&answer).map(|mut answer| answer["result"].take()).map_err(|_| Trouble::Unreachable)
    };
    let info = read(json!({ "jsonrpc": "2.0", "id": "0", "method": "get_info" }))?;
    let height = info["height"].as_u64().ok_or(Trouble::Unreachable)?;
    let genesis = read(json!({ "jsonrpc": "2.0", "id": "0", "method": "on_get_block_hash", "params": [0] }))?;
    if genesis != GENESIS {
        return Err(Trouble::Unknown);
    }
    let behind = info["target_height"].as_u64().is_some_and(|target| target > height + 2);
    let syncing = behind || (info["nettype"] == "mainnet" && info["synchronized"] == false);
    Ok(Health { chain: chains::find(MONERO).ok_or(Trouble::Unknown)?, height, syncing })
}

fn call(value: &Value) -> bool {
    value["method"].as_str().is_some_and(|method| CALLS.contains(&method))
}

fn allowed(route: &str, body: &[u8]) -> bool {
    match route {
        "get_height" => body.is_empty(),
        "json_rpc" => match serde_json::from_slice::<Value>(body) {
            Ok(Value::Array(list)) => (1..=MOST_CALLS).contains(&list.len()) && list.iter().all(call),
            Ok(value) => call(&value),
            Err(_) => false,
        },
        "send_raw_transaction" => serde_json::from_slice::<Value>(body).is_ok_and(|value| value["tx_as_hex"].is_string()),
        _ => BINARY.contains(&route),
    }
}

pub fn pass(address: &str, route: &str, body: &[u8]) -> Outcome<Vec<u8>> {
    if !allowed(route, body) {
        return Err(Trouble::Invalid);
    }
    let kind = if route.ends_with(".bin") { "application/octet-stream" } else { "application/json" };
    match http::post(address, route, kind, body)? {
        (200, answer) => Ok(answer),
        _ => Err(Trouble::Unreachable),
    }
}

pub fn ask(address: &str, route: &str, params: &[Value]) -> Outcome<Value> {
    let [Value::String(body)] = params else { return Err(Trouble::Invalid) };
    let body = URL_SAFE_NO_PAD.decode(body).map_err(|_| Trouble::Invalid)?;
    pass(address, route, &body).map(|answer| json!({ "answer": URL_SAFE_NO_PAD.encode(answer) }))
}

#[cfg(test)]
mod tests {
    use super::allowed;

    #[test]
    fn only_wallet_routes_reach_the_node() {
        assert!(allowed("get_height", b""));
        assert!(allowed("get_blocks.bin", b"any"));
        assert!(allowed("json_rpc", br#"[{"method":"on_get_block_hash","params":[1]}]"#));
        assert!(allowed("send_raw_transaction", br#"{"tx_as_hex":"00"}"#));
        for (route, body) in [("json_rpc", &br#"{"method":"set_bans"}"#[..]), ("json_rpc", b"[]"), ("stop_daemon", b""), ("start_mining", b"{}"), ("../stop_daemon", b""), ("send_raw_transaction", b"{}")] {
            assert!(!allowed(route, body), "{route}");
        }
    }
}
