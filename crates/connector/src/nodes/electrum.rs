use super::{esplora, outdated, result, script, seal, Health, Outcome, Trouble};
use crate::chains::{self, Chain, Family, Format};
use crate::tor;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;

const KNOCK: Duration = Duration::from_secs(4);
const PATIENCE: Duration = Duration::from_secs(40);
const MOST: u64 = 48 * 1024 * 1024;
const MOST_IDLE: usize = 6;
const MOST_INPUTS: usize = 400;
const RECENT: usize = 25;
const COIN: f64 = 100_000_000.0;
const HEADER_TIME: std::ops::Range<usize> = 68..72;

type Query = (&'static str, Value);

static IDLE: LazyLock<Mutex<HashMap<String, Vec<Line>>>> = LazyLock::new(Mutex::default);

trait Wire: Read + Write + Send {}

impl<T: Read + Write + Send> Wire for T {}

struct Line {
    reader: BufReader<Box<dyn Wire>>,
    next: u64,
}

fn knock(address: &str) -> Option<TcpStream> {
    if tor::is_onion(address) {
        let (host, port) = address.rsplit_once(':')?;
        return tor::reach(&tor::place()?, host, port.parse().ok()?).ok();
    }
    address.to_socket_addrs().ok()?.find_map(|place| TcpStream::connect_timeout(&place, KNOCK).ok())
}

impl Line {
    fn open(address: &str) -> Outcome<Self> {
        let sealed = seal::parted(address);
        let stream = knock(sealed.map_or(address, |(place, _)| place)).ok_or(Trouble::Unreachable)?;
        let ready = stream.set_read_timeout(Some(PATIENCE)).and(stream.set_write_timeout(Some(PATIENCE))).and(stream.set_nodelay(true));
        ready.map_err(|_| Trouble::Unreachable)?;
        let wire: Box<dyn Wire> = match sealed {
            Some((place, print)) => Box::new(seal::wrap(stream, place, print)?),
            None => Box::new(stream),
        };
        let mut line = Self { reader: BufReader::new(wire), next: 0 };
        let greeting = line.exchange(&[("server.version", json!(["Livra Node Connector", "1.4"]))])?;
        greeting[0].is_ok().then_some(line).ok_or(Trouble::Unreachable)
    }

    fn exchange(&mut self, queries: &[Query]) -> Outcome<Vec<Result<Value, Value>>> {
        let first = self.next;
        let mut text = String::new();
        for (method, params) in queries {
            text.push_str(&json!({ "jsonrpc": "2.0", "id": self.next, "method": method, "params": params }).to_string());
            text.push('\n');
            self.next += 1;
        }
        self.reader.get_mut().write_all(text.as_bytes()).map_err(|_| Trouble::Unreachable)?;
        let mut answers: Vec<Option<Result<Value, Value>>> = vec![None; queries.len()];
        let mut missing = queries.len();
        while missing > 0 {
            let mut line = Vec::new();
            let length = self.reader.by_ref().take(MOST).read_until(b'\n', &mut line).map_err(|_| Trouble::Unreachable)?;
            if length == 0 {
                return Err(Trouble::Unreachable);
            }
            let mut answer: Value = serde_json::from_slice(&line).map_err(|_| Trouble::Unreachable)?;
            let place = answer["id"].as_u64().and_then(|id| id.checked_sub(first)).and_then(|place| answers.get_mut(place as usize));
            if let Some(slot) = place.filter(|slot| slot.is_none()) {
                let error = answer["error"].take();
                *slot = Some(if error.is_null() { Ok(answer["result"].take()) } else { Err(error) });
                missing -= 1;
            }
        }
        answers.into_iter().collect::<Option<_>>().ok_or(Trouble::Unreachable)
    }
}

fn idle<T>(work: impl FnOnce(&mut HashMap<String, Vec<Line>>) -> T) -> T {
    work(&mut IDLE.lock().unwrap_or_else(PoisonError::into_inner))
}

fn query(address: &str, queries: &[Query]) -> Outcome<Vec<Result<Value, Value>>> {
    if queries.is_empty() {
        return Ok(Vec::new());
    }
    let keep = |line: Line| {
        idle(|lines| {
            let waiting = lines.entry(address.to_string()).or_default();
            if waiting.len() < MOST_IDLE {
                waiting.push(line);
            }
        });
    };
    if let Some(mut line) = idle(|lines| lines.get_mut(address).and_then(Vec::pop)) {
        if let Ok(answers) = line.exchange(queries) {
            keep(line);
            return Ok(answers);
        }
    }
    let mut line = Line::open(address)?;
    let answers = line.exchange(queries)?;
    keep(line);
    Ok(answers)
}

fn all(address: &str, queries: &[Query]) -> Outcome<Vec<Value>> {
    query(address, queries)?.into_iter().map(|answer| answer.map_err(|_| Trouble::Unreachable)).collect()
}

fn one(address: &str, method: &'static str, params: Value) -> Outcome<Value> {
    Ok(all(address, &[(method, params)])?.remove(0))
}

fn bytes(value: &Value) -> Outcome<Vec<u8>> {
    hex::decode(value.as_str().unwrap_or_default()).ok().filter(|bytes| !bytes.is_empty()).ok_or(Trouble::Unreachable)
}

fn backwards(bytes: &[u8]) -> String {
    hex::encode(bytes.iter().rev().copied().collect::<Vec<u8>>())
}

fn place(script: &[u8]) -> String {
    backwards(&Sha256::digest(script))
}

fn genesis(address: &str) -> Outcome<String> {
    Block::read(0, &one(address, "blockchain.block.header", json!([0]))?).map(|block| block.hash)
}

struct Block {
    height: u64,
    time: u64,
    hash: String,
}

impl Block {
    fn read(height: u64, header: &Value) -> Outcome<Self> {
        let header = bytes(header)?;
        let time = header.get(HEADER_TIME).and_then(|bytes| bytes.try_into().ok()).map(u32::from_le_bytes).ok_or(Trouble::Unreachable)?;
        Ok(Self { height, time: u64::from(time), hash: backwards(&Sha256::digest(Sha256::digest(header))) })
    }
}

fn tip(address: &str) -> Outcome<Block> {
    let tip = one(address, "blockchain.headers.subscribe", json!([]))?;
    Block::read(tip["height"].as_u64().ok_or(Trouble::Unreachable)?, &tip["hex"])
}

pub fn examine(address: &str) -> Outcome<Health> {
    let chain = chains::by_genesis(&genesis(address)?).ok_or(Trouble::Unknown)?;
    let tip = tip(address)?;
    Ok(Health { chain, height: tip.height, syncing: outdated(chain, tip.time) })
}

fn summary(address: &str, script: &[u8]) -> Outcome<Value> {
    let place = json!([place(script)]);
    let found = all(address, &[("blockchain.scripthash.get_balance", place.clone()), ("blockchain.scripthash.get_history", place)])?;
    let (balance, history) = (&found[0], found[1].as_array().ok_or(Trouble::Unreachable)?);
    let (held, waiting) = balance["confirmed"].as_i64().zip(balance["unconfirmed"].as_i64()).ok_or(Trouble::Unreachable)?;
    let mined = history.iter().filter(|entry| entry["height"].as_i64().is_some_and(|height| height > 0)).count();
    Ok(json!({
        "chain_stats": { "funded_txo_sum": held, "spent_txo_sum": 0, "tx_count": mined },
        "mempool_stats": { "funded_txo_sum": waiting.max(0), "spent_txo_sum": (-waiting).max(0), "tx_count": history.len() - mined },
    }))
}

fn status(height: i64) -> Value {
    if height > 0 {
        json!({ "confirmed": true, "block_height": height })
    } else {
        json!({ "confirmed": false })
    }
}

fn unspent(address: &str, script: &[u8]) -> Outcome<Value> {
    let found = one(address, "blockchain.scripthash.listunspent", json!([place(script)]))?;
    let coins = found.as_array().ok_or(Trouble::Unreachable)?.iter();
    Ok(coins.map(|coin| json!({ "txid": coin["tx_hash"], "vout": coin["tx_pos"], "value": coin["value"], "status": status(coin["height"].as_i64().unwrap_or_default()) })).collect())
}

fn settled(address: &str, height: i64) -> Outcome<Value> {
    let mut status = status(height);
    if let Some(height) = u64::try_from(height).ok().filter(|height| *height > 0) {
        let block = Block::read(height, &one(address, "blockchain.block.header", json!([height]))?)?;
        status["block_hash"] = json!(block.hash);
        status["block_time"] = json!(block.time);
    }
    Ok(status)
}

fn height_of(address: &str, format: &Format, id: &str, outputs: &[script::Output]) -> Outcome<i64> {
    if let Some(height) = query(address, &[("blockchain.transaction.get_height", json!([id]))])?.remove(0).ok().and_then(|height| height.as_i64()) {
        return Ok(height);
    }
    for output in outputs.iter().filter(|output| script::to_address(format, &output.script).is_some()) {
        let history = query(address, &[("blockchain.scripthash.get_history", json!([place(&output.script)]))])?.remove(0).unwrap_or_default();
        if let Some(entry) = history.as_array().and_then(|list| list.iter().find(|entry| entry["tx_hash"] == id)) {
            return Ok(entry["height"].as_i64().unwrap_or_default());
        }
    }
    Ok(0)
}

fn recent(address: &str, format: &Format, script: &[u8]) -> Outcome<Value> {
    let history = one(address, "blockchain.scripthash.get_history", json!([place(script)]))?;
    let mut list: Vec<(i64, &str)> = history.as_array().ok_or(Trouble::Unreachable)?.iter().map(|entry| entry["height"].as_i64().zip(entry["tx_hash"].as_str())).collect::<Option<_>>().ok_or(Trouble::Unreachable)?;
    list.sort_by_key(|(height, _)| if *height > 0 { -height } else { i64::MIN });
    list.into_iter().take(RECENT).filter_map(|(height, id)| transaction(address, format, id, Some(height)).transpose()).collect()
}

fn transaction(address: &str, format: &Format, id: &str, height: Option<i64>) -> Outcome<Option<Value>> {
    let Ok(raw) = query(address, &[("blockchain.transaction.get", json!([id]))])?.remove(0) else { return Ok(None) };
    let found = script::parse(&bytes(&raw)?).ok_or(Trouble::Unreachable)?;
    if found.inputs.len() > MOST_INPUTS {
        return Err(Trouble::Unreachable);
    }
    let minted = found.inputs.iter().any(|input| input.tx == [0; 32]);
    let wanted = if minted { Vec::new() } else { found.inputs.iter().map(|input| backwards(&input.tx)).collect() };
    let mut names = wanted.clone();
    names.sort();
    names.dedup();
    let queries: Vec<Query> = names.iter().map(|name| ("blockchain.transaction.get", json!([name]))).collect();
    let earlier = all(address, &queries)?.iter().map(|raw| script::parse(&bytes(raw)?).ok_or(Trouble::Unreachable)).collect::<Outcome<Vec<_>>>()?;
    let mut paid = 0u64;
    let mut inputs = Vec::new();
    for (name, input) in wanted.iter().zip(&found.inputs) {
        let before = names.binary_search(name).ok().and_then(|at| earlier[at].outputs.get(input.position as usize)).ok_or(Trouble::Unreachable)?;
        paid = paid.checked_add(before.value).ok_or(Trouble::Unreachable)?;
        inputs.push(json!({ "txid": name, "vout": input.position, "prevout": { "scriptpubkey_address": script::to_address(format, &before.script), "value": before.value } }));
    }
    let outputs: Vec<Value> = found.outputs.iter().map(|output| json!({ "scriptpubkey_address": script::to_address(format, &output.script), "value": output.value })).collect();
    let kept: u64 = found.outputs.iter().map(|output| output.value).sum();
    let height = height.map_or_else(|| height_of(address, format, id, &found.outputs), Ok)?;
    let mut answer = json!({ "txid": id, "vin": inputs, "vout": outputs, "status": settled(address, height)? });
    if !minted {
        answer["fee"] = json!(paid.saturating_sub(kept));
    }
    Ok(Some(answer))
}

pub fn recommended(rates: &Value) -> String {
    let thousandths = (rates["1"].as_f64().unwrap_or_default() * 1000.0).round() as u64;
    json!({ "fastestFee": thousandths.div_ceil(1000).max(1) }).to_string()
}

fn fees(address: &str) -> Outcome<Value> {
    let found = one(address, "blockchain.estimatefee", json!([1])).ok().and_then(|value| value.as_f64()).filter(|rate| *rate > 0.0);
    let rate = match found {
        Some(rate) => rate,
        None => one(address, "blockchain.relayfee", json!([]))?.as_f64().ok_or(Trouble::Unreachable)?,
    };
    Ok(json!({ "1": rate * COIN / 1000.0 }))
}

pub fn read(address: &str, format: &Format, path: &str) -> Outcome<Option<String>> {
    let script = |owner: &str| script::of_address(format, owner).ok_or(Trouble::Invalid);
    match path.split('/').collect::<Vec<_>>().as_slice() {
        ["block-height", "0"] => genesis(address).map(Some),
        ["blocks", "tip", "height"] => tip(address).map(|tip| Some(tip.height.to_string())),
        ["blocks"] => tip(address).map(|tip| Some(json!([{ "id": tip.hash, "height": tip.height, "timestamp": tip.time }]).to_string())),
        ["v1", "fees", "recommended"] => fees(address).map(|found| Some(recommended(&found))),
        ["fee-estimates"] => fees(address).map(|found| Some(found.to_string())),
        ["address", owner] => summary(address, &script(owner)?).map(|found| Some(found.to_string())),
        ["address", owner, "utxo"] => unspent(address, &script(owner)?).map(|found| Some(found.to_string())),
        ["address", owner, "txs"] => recent(address, format, &script(owner)?).map(|found| Some(found.to_string())),
        ["tx", id] => Ok(transaction(address, format, id, None)?.map(|found| found.to_string())),
        _ => Ok(None),
    }
}

pub fn ask(address: &str, chain: &Chain, method: &str, params: &[Value]) -> Outcome<Value> {
    let Family::Coin { format, .. } = &chain.family else { return Err(Trouble::Invalid) };
    match method {
        "get" => esplora::paths(params)?.into_iter().map(|path| read(address, format, path)).collect::<Outcome<Vec<_>>>().map(|found| result(json!(found))),
        "send" => match query(address, &[("blockchain.transaction.broadcast", json!([esplora::raw(params)?]))])?.remove(0) {
            Ok(_) => Ok(result(json!(true))),
            Err(error) => {
                let message = error["message"].as_str().or(error.as_str()).unwrap_or("refused");
                if message.contains("already") {
                    return Ok(result(json!(true)));
                }
                Ok(json!({ "error": { "message": message.chars().take(200).collect::<String>() } }))
            }
        },
        _ => Err(Trouble::Invalid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_is_rounded_up_only_when_it_has_to_be() {
        for (rate, fee) in [(0.0, 1), (1.0000000000000002, 1), (1.001, 2), (12.4, 13)] {
            assert_eq!(recommended(&json!({ "1": rate })), json!({ "fastestFee": fee }).to_string());
        }
    }
}
