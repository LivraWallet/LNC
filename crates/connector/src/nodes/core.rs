use super::{electrum, esplora, http, outdated, result, Health, Outcome, Trouble};
use crate::chains;
use serde_json::{json, Value};

const COIN: f64 = 100_000_000.0;
const SOON: u64 = 2;
const KNOWN: i64 = -27;

fn call(address: &str, method: &str, params: Value) -> Outcome<Result<Value, Value>> {
    let body = json!({ "jsonrpc": "1.0", "id": 0, "method": method, "params": params }).to_string();
    let (_, answer) = http::post(address, "", "application/json", body.as_bytes())?;
    let mut answer: Value = serde_json::from_slice(&answer).map_err(|_| Trouble::Unreachable)?;
    let error = answer["error"].take();
    Ok(if error.is_null() { Ok(answer["result"].take()) } else { Err(error) })
}

fn one(address: &str, method: &str, params: Value) -> Outcome<Value> {
    call(address, method, params)?.map_err(|_| Trouble::Unreachable)
}

fn genesis(address: &str) -> Outcome<String> {
    one(address, "getblockhash", json!([0]))?.as_str().map(str::to_string).ok_or(Trouble::Unreachable)
}

fn tip(address: &str) -> Outcome<Value> {
    let state = one(address, "getblockchaininfo", json!([]))?;
    let header = one(address, "getblockheader", json!([state["bestblockhash"]]))?;
    let (height, time) = header["height"].as_u64().zip(header["time"].as_u64()).ok_or(Trouble::Unreachable)?;
    Ok(json!({ "id": header["hash"], "height": height, "timestamp": time, "syncing": state["initialblockdownload"] }))
}

pub fn examine(address: &str) -> Outcome<Health> {
    let chain = chains::by_genesis(&genesis(address)?).ok_or(Trouble::Unknown)?;
    let tip = tip(address)?;
    let syncing = (chain.public && tip["syncing"] != false) || outdated(chain, tip["timestamp"].as_u64().unwrap_or_default());
    Ok(Health { chain, height: tip["height"].as_u64().unwrap_or_default(), syncing })
}

fn fees(address: &str) -> Outcome<Value> {
    let found = one(address, "estimatesmartfee", json!([SOON]))?["feerate"].as_f64();
    let rate = match found {
        Some(rate) => rate,
        None => one(address, "getmempoolinfo", json!([]))?["mempoolminfee"].as_f64().ok_or(Trouble::Unreachable)?,
    };
    Ok(json!({ "1": rate * COIN / 1000.0 }))
}

pub fn read(address: &str, path: &str) -> Outcome<Option<String>> {
    match path {
        "block-height/0" => genesis(address).map(Some),
        "blocks/tip/height" => tip(address).map(|tip| Some(tip["height"].to_string())),
        "blocks" => tip(address).map(|tip| Some(json!([{ "id": tip["id"], "height": tip["height"], "timestamp": tip["timestamp"] }]).to_string())),
        "fee-estimates" => fees(address).map(|found| Some(found.to_string())),
        "v1/fees/recommended" => fees(address).map(|found| Some(electrum::recommended(&found))),
        _ => Err(Trouble::Unsupported),
    }
}

pub fn ask(address: &str, method: &str, params: &[Value]) -> Outcome<Value> {
    match method {
        "get" => esplora::paths(params)?.into_iter().map(|path| read(address, path)).collect::<Outcome<Vec<_>>>().map(|found| result(json!(found))),
        "send" => match call(address, "sendrawtransaction", json!([esplora::raw(params)?]))? {
            Ok(_) => Ok(result(json!(true))),
            Err(error) if error["code"] == KNOWN => Ok(result(json!(true))),
            Err(error) => Ok(json!({ "error": { "message": error["message"].as_str().unwrap_or("refused").chars().take(200).collect::<String>() } })),
        },
        _ => Err(Trouble::Invalid),
    }
}
