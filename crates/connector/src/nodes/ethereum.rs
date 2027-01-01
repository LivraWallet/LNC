use super::{hexadecimal, http, result, Health, Outcome, Trouble};
use crate::chains;
use serde_json::{json, Value};

const MOST_CALL: usize = 800_000;
const MOST_RAW: usize = 400_000;

fn call(address: &str, method: &str, params: &[Value]) -> Outcome<Value> {
    let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
    let (_, answer) = http::post(address, "", "application/json", body.as_bytes())?;
    let mut answer: Value = serde_json::from_slice(&answer).map_err(|_| Trouble::Unreachable)?;
    match (answer.get_mut("result").map(Value::take), answer.get_mut("error").map(Value::take).filter(|error| !error.is_null())) {
        (_, Some(error)) => Ok(json!({ "error": { "code": error["code"], "message": error["message"], "data": error["data"] } })),
        (Some(value), None) => Ok(result(value)),
        _ => Err(Trouble::Unreachable),
    }
}

fn number(value: &Value) -> Option<u64> {
    u64::from_str_radix(value.as_str()?.strip_prefix("0x")?, 16).ok()
}

pub fn examine(address: &str) -> Outcome<Health> {
    let read = |method: &str| call(address, method, &[]).map(|answer| answer["result"].clone());
    let chain = number(&read("eth_chainId")?).ok_or(Trouble::Unreachable)?;
    let chain = chains::by_evm(chain).ok_or(Trouble::Unknown)?;
    let syncing = read("eth_syncing")?.is_object();
    let height = number(&read("eth_blockNumber")?).ok_or(Trouble::Unreachable)?;
    Ok(Health { chain, height, syncing: syncing || (chain.public && height == 0) })
}

fn hex(value: &Value, most: usize) -> bool {
    value.as_str().and_then(|text| text.strip_prefix("0x")).is_some_and(|text| text.is_empty() || hexadecimal(text, most))
}

fn amount(value: &Value) -> bool {
    value.as_str().and_then(|text| text.strip_prefix("0x")).is_some_and(|text| (1..=64).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn sized(value: &Value, size: usize) -> bool {
    value.as_str().is_some_and(|text| text.len() == size + 2) && hex(value, size)
}

fn block(rest: &[Value]) -> bool {
    match rest {
        [] => true,
        [at] => matches!(at.as_str(), Some("latest" | "pending")) || amount(at),
        _ => false,
    }
}

fn simulated(value: &Value) -> bool {
    value.as_object().is_some_and(|fields| {
        fields.iter().all(|(name, value)| match name.as_str() {
            "to" | "from" => sized(value, 40),
            "data" | "input" => hex(value, MOST_CALL),
            "value" => amount(value),
            _ => false,
        })
    })
}

fn allowed(method: &str, params: &[Value]) -> bool {
    match (method, params) {
        ("eth_chainId" | "eth_blockNumber" | "eth_gasPrice" | "eth_maxPriorityFeePerGas", []) => true,
        ("eth_getTransactionCount" | "eth_getCode" | "eth_getBalance", [owner, rest @ ..]) => sized(owner, 40) && block(rest),
        ("eth_getBlockByNumber", [at, Value::Bool(false)]) => block(std::slice::from_ref(at)),
        ("eth_getTransactionByHash" | "eth_getTransactionReceipt", [hash]) => sized(hash, 64),
        ("eth_call" | "eth_estimateGas", [request, rest @ ..]) => simulated(request) && block(rest),
        ("eth_sendRawTransaction", [raw]) => raw.as_str() != Some("0x") && hex(raw, MOST_RAW),
        _ => false,
    }
}

pub fn ask(address: &str, method: &str, params: &[Value]) -> Outcome<Value> {
    if !allowed(method, params) {
        return Err(Trouble::Invalid);
    }
    call(address, method, params)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "0xd8dA6BF26964aF9D7eEd9e03E53415D37aA96045";

    #[test]
    fn only_wallet_questions_reach_the_node() {
        let pass = |method: &str, params: Value| allowed(method, params.as_array().unwrap());
        assert!(pass("eth_chainId", json!([])));
        assert!(pass("eth_getTransactionCount", json!([OWNER, "pending"])));
        assert!(pass("eth_call", json!([{ "to": OWNER, "data": "0x82ad56cb" }, "latest"])));
        assert!(pass("eth_estimateGas", json!([{ "from": OWNER, "to": OWNER, "value": "0x1" }])));
        assert!(pass("eth_sendRawTransaction", json!(["0x02f8"])));
        assert!(!pass("eth_sendRawTransaction", json!(["0x"])));
        assert!(!pass("eth_getBlockByNumber", json!(["latest", true])));
        assert!(!pass("eth_call", json!([{ "to": OWNER }, "latest", { "0x0": {} }])));
        for method in ["eth_getLogs", "debug_traceTransaction", "admin_peers", "personal_listAccounts", "eth_accounts", "eth_sendTransaction", "miner_start"] {
            assert!(!pass(method, json!([])), "{method}");
        }
    }
}
