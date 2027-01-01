use crate::included;
use crate::live::{Link, Live, Pairing, Shared};
use crate::nodes::{self, Trouble};
use crate::state::{decode, encode, Phone, Place, MOST_PHONES};
use crate::tor;
use futures_util::{SinkExt, StreamExt};
use livra_link::message::{Action, Answer, Grants, Request, MOST_ASKED};
use livra_link::{Channel, Reception};
use serde_json::value::{to_raw_value, RawValue};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, Semaphore};
use tokio::time::{interval, sleep, timeout, Instant, MissedTickBehavior};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{Error, Message};
use tokio_tungstenite::{client_async_tls, MaybeTlsStream, WebSocketStream};

const SERVERS: [&str; 3] = ["https://api.livrawallet.com", "https://livrawallet.glazastov.net", "https://livrawallet.baioneta.com"];
const KNOCK: Duration = Duration::from_secs(15);
const GLANCE: Duration = Duration::from_secs(1);
const BEAT: Duration = Duration::from_secs(25);
const SILENCE: Duration = Duration::from_secs(70);
const PAUSES: [u64; 5] = [1, 2, 5, 10, 20];
const AT_ONCE: usize = 24;
const MOST_CHANNELS: usize = 32;
const HEAD: usize = 5;
const OPENED: u8 = 0;
const DATA: u8 = 1;
const CLOSED: u8 = 2;
const MOST_NAME: usize = 40;

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

enum Side {
    New,
    Open { channel: Box<Channel>, key: String, guest: [u8; 32], pairing: bool },
}

struct Reply {
    channel: u32,
    key: String,
    answer: Answer,
}

fn servers() -> Vec<String> {
    match std::env::var("LNC_SERVER") {
        Ok(server) if !server.trim().is_empty() => vec![server.trim().trim_end_matches('/').to_string()],
        _ => SERVERS.map(str::to_string).to_vec(),
    }
}

fn proxy(host: &str) -> Option<(String, Option<String>)> {
    let read = |names: [&str; 2]| names.iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()));
    if read(["NO_PROXY", "no_proxy"]).is_some_and(|list| list.split(',').map(|entry| entry.trim().trim_start_matches(['*', '.'])).any(|entry| !entry.is_empty() && host.ends_with(entry))) {
        return None;
    }
    let address = read(["HTTPS_PROXY", "https_proxy"])?;
    let place = address.strip_prefix("http://").unwrap_or(&address).trim_end_matches('/').to_string();
    Some(match place.rsplit_once('@') {
        Some((login, host)) => (host.to_string(), Some(base64::Engine::encode(&base64::engine::general_purpose::STANDARD, login))),
        None => (place, None),
    })
}

async fn reach(host: &str, port: u16, secure: bool, hidden: Option<&str>) -> io::Result<TcpStream> {
    if let Some(place) = hidden {
        let (place, host) = (place.to_string(), host.to_string());
        let stream = tokio::task::spawn_blocking(move || tor::reach(&place, &host, port)).await.map_err(io::Error::other)??;
        stream.set_nonblocking(true)?;
        return TcpStream::from_std(stream);
    }
    let Some((place, login)) = proxy(host).filter(|_| secure) else { return TcpStream::connect((host, port)).await };
    let mut stream = TcpStream::connect(place).await?;
    let login = login.map(|login| format!("proxy-authorization: Basic {login}\r\n")).unwrap_or_default();
    stream.write_all(format!("CONNECT {host}:{port} HTTP/1.1\r\nhost: {host}:{port}\r\n{login}\r\n").as_bytes()).await?;
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") && answer.len() < 8192 {
        answer.push(stream.read_u8().await?);
    }
    let accepted = answer.split(|byte| *byte == b' ').nth(1) == Some(b"200");
    accepted.then_some(stream).ok_or_else(|| io::Error::new(io::ErrorKind::ConnectionRefused, "the proxy refused the connection"))
}

async fn connect(server: &str, place: Option<&Place>, hidden: Option<&str>) -> Result<(Socket, Option<Place>), Error> {
    let target = format!("{}/v1/nodes/host", server.replacen("http", "ws", 1));
    let mut request = target.into_client_request()?;
    let secure = request.uri().scheme_str() == Some("wss");
    let host = request.uri().host().unwrap_or_default().trim_matches(['[', ']']).to_string();
    let port = request.uri().port_u16().unwrap_or(if secure { 443 } else { 80 });
    if let Some(Place { id, token }) = place {
        let value = format!("Bearer {id}.{token}").parse().map_err(|_| Error::AttackAttempt)?;
        request.headers_mut().insert("authorization", value);
    }
    let stream = reach(&host, port, secure, hidden).await?;
    stream.set_nodelay(true)?;
    let (socket, response) = client_async_tls(request, stream).await?;
    let given = response.headers().get("livra-node").and_then(|value| value.to_str().ok()).and_then(|text| text.split_once('.'));
    Ok((socket, given.map(|(id, token)| Place { id: id.to_string(), token: token.to_string() })))
}

fn refused(error: &Error) -> bool {
    matches!(error, Error::Http(response) if response.status().as_u16() == 401)
}

pub async fn serve(shared: Shared) {
    let servers = servers();
    let mut attempt = 0;
    loop {
        while shared.live().state.nodes.is_empty() {
            shared.live().link = Link::Closed;
            if shared.live().state.tor.as_deref() == Some(included::NAME) {
                included::place();
            }
            let _ = timeout(GLANCE, shared.changed.notified()).await;
        }
        shared.live().link = Link::Opening;
        let server = &servers[attempt % servers.len()];
        let place = shared.live().state.place.clone();
        let hidden = shared.live().state.tor.clone();
        if hidden.as_deref() == Some(included::NAME) {
            while shared.live().state.tor == hidden && (included::place().is_none() || !included::is_ready()) {
                let _ = timeout(GLANCE, shared.changed.notified()).await;
            }
            if shared.live().state.tor != hidden {
                continue;
            }
        }
        let patience = if hidden.is_some() { KNOCK + tor::PATIENCE } else { KNOCK };
        match timeout(patience, connect(server, place.as_ref(), hidden.as_deref())).await {
            Ok(Ok((socket, given))) => {
                let kept = given.is_none_or(|place| shared.change(|state| state.place = Some(place)).is_ok());
                if kept {
                    let since = Instant::now();
                    shared.live().link = Link::Open;
                    talk(&shared, socket, hidden.as_ref()).await;
                    if since.elapsed() > SILENCE || shared.live().state.tor != hidden {
                        attempt = 0;
                    }
                }
            }
            Ok(Err(error)) if refused(&error) => {
                let _ = shared.change(|state| state.place = None);
            }
            _ => {}
        }
        {
            let mut live = shared.live();
            live.link = Link::Waiting;
            live.present.clear();
        }
        let pause = Duration::from_secs(PAUSES[attempt.min(PAUSES.len() - 1)]);
        let _ = timeout(pause, moved(&shared, hidden.as_ref())).await;
        attempt += 1;
    }
}

async fn moved(shared: &Shared, hidden: Option<&String>) {
    while shared.live().state.tor.as_ref() == hidden {
        let _ = timeout(GLANCE, shared.changed.notified()).await;
    }
}

fn framed(channel: u32, kind: u8, data: &[u8]) -> Message {
    Message::binary([&channel.to_be_bytes()[..], &[kind], data].concat())
}

fn done(id: u64, value: &impl serde::Serialize) -> Answer {
    match to_raw_value(value) {
        Ok(done) => Answer { id, done: Some(done), fault: None },
        Err(_) => fault(id, Trouble::Invalid),
    }
}

fn fault(id: u64, trouble: Trouble) -> Answer {
    Answer { id, done: None, fault: Some(trouble.code().to_string()) }
}

fn tidy(live: &Live, grants: Grants) -> Grants {
    grants.into_iter().filter(|(chain, _)| live.state.nodes.iter().any(|node| node.chain == *chain)).collect()
}

fn letters(name: &str) -> String {
    let clean: String = name.chars().filter(|letter| !letter.is_control()).take(MOST_NAME).collect();
    clean.trim().to_string()
}

async fn talk(shared: &Shared, mut socket: Socket, hidden: Option<&String>) {
    let (answers, mut answered) = mpsc::channel::<Reply>(AT_ONCE);
    let room = Arc::new(Semaphore::new(AT_ONCE));
    let mut sides: HashMap<u32, Side> = HashMap::new();
    let mut beat = interval(BEAT);
    beat.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut glance = interval(GLANCE);
    glance.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut heard = Instant::now();
    let mut outgoing: Vec<Message> = Vec::new();
    loop {
        tokio::select! {
            _ = beat.tick() => {
                if heard.elapsed() > SILENCE {
                    return;
                }
                outgoing.push(Message::text("ping"));
            }
            _ = async { tokio::select! { _ = glance.tick() => {} _ = shared.changed.notified() => {} } } => {
                let live = shared.live();
                if live.state.tor.as_ref() != hidden || live.state.nodes.is_empty() {
                    return;
                }
                let gone: Vec<u32> = sides.iter().filter(|(_, side)| matches!(side, Side::Open { key, pairing: false, .. } if live.phone(key).is_none())).map(|(number, _)| *number).collect();
                drop(live);
                for number in gone {
                    leave(shared, &mut sides, number);
                    outgoing.push(framed(number, CLOSED, &[]));
                }
            }
            reply = answered.recv() => {
                let Some(Reply { channel: number, key, answer }) = reply else { return };
                let Some(Side::Open { channel, key: owner, .. }) = sides.get_mut(&number) else { continue };
                if *owner != key {
                    continue;
                }
                match serde_json::to_vec(&answer).ok().and_then(|text| channel.seal(&text).ok()) {
                    Some(pieces) => outgoing.extend(pieces.iter().map(|piece| framed(number, DATA, piece))),
                    None => {
                        leave(shared, &mut sides, number);
                        outgoing.push(framed(number, CLOSED, &[]));
                    }
                }
            }
            message = socket.next() => {
                let Some(Ok(message)) = message else { return };
                heard = Instant::now();
                let Message::Binary(bytes) = message else { continue };
                let Some((head, data)) = bytes.split_at_checked(HEAD) else { continue };
                let number = u32::from_be_bytes([head[0], head[1], head[2], head[3]]);
                match head[4] {
                    OPENED => {
                        leave(shared, &mut sides, number);
                        if sides.len() < MOST_CHANNELS {
                            sides.insert(number, Side::New);
                        } else {
                            outgoing.push(framed(number, CLOSED, &[]));
                        }
                    }
                    CLOSED => leave(shared, &mut sides, number),
                    DATA => {
                        let known = sides.contains_key(&number);
                        match hear(shared, &mut sides, number, data, &answers, &room) {
                            Some(mut list) => outgoing.append(&mut list),
                            None if known => {
                                leave(shared, &mut sides, number);
                                outgoing.push(framed(number, CLOSED, &[]));
                            }
                            None => outgoing.push(framed(number, CLOSED, &[])),
                        }
                    }
                    _ => {}
                }
            }
        }
        for message in outgoing.drain(..) {
            if !matches!(timeout(KNOCK, socket.send(message)).await, Ok(Ok(()))) {
                return;
            }
        }
    }
}

fn leave(shared: &Shared, sides: &mut HashMap<u32, Side>, number: u32) {
    let Some(Side::Open { key, guest, pairing, .. }) = sides.remove(&number) else { return };
    let mut live = shared.live();
    if !sides.values().any(|side| matches!(side, Side::Open { key: other, .. } if *other == key)) {
        live.present.remove(&key);
    }
    if pairing && live.pairing == Pairing::Seen && live.ticket.as_ref().is_some_and(|ticket| ticket.guest == Some(guest)) {
        live.ticket = None;
        live.pairing = Pairing::Showing;
    }
}

fn hear(shared: &Shared, sides: &mut HashMap<u32, Side>, number: u32, data: &[u8], answers: &mpsc::Sender<Reply>, room: &Arc<Semaphore>) -> Option<Vec<Message>> {
    match sides.get_mut(&number)? {
        side @ Side::New => {
            let mut live = shared.live();
            let id = live.state.place.as_ref().and_then(|place| decode(&place.id))?;
            let reception = Reception::start(&id, &live.keys()?, data).ok()?;
            let guest = reception.guest;
            let key = encode(&guest);
            let (secret, pairing) = live.admit(&guest, &key)?;
            let (channel, answer) = reception.accept(&secret).ok()?;
            if !pairing {
                live.present.insert(key.clone());
            }
            *side = Side::Open { channel: Box::new(channel), key, guest, pairing };
            Some(vec![framed(number, DATA, &answer)])
        }
        Side::Open { channel, key, guest, pairing } => {
            let Some(text) = channel.open(data, MOST_ASKED).ok()? else { return Some(Vec::new()) };
            let Request { id, action } = serde_json::from_slice(&text).ok()?;
            let answer = if *pairing { introduce(shared, key, guest, pairing, id, action)? } else { attend(shared, number, key, id, action, answers, room)? };
            let Some(answer) = answer else { return Some(Vec::new()) };
            let pieces = channel.seal(&serde_json::to_vec(&answer).ok()?).ok()?;
            Some(pieces.iter().map(|piece| framed(number, DATA, piece)).collect())
        }
    }
}

fn introduce(shared: &Shared, key: &str, guest: &[u8; 32], pairing: &mut bool, id: u64, action: Action) -> Option<Option<Answer>> {
    let mut live = shared.live();
    let ticket = live.ticket.as_mut().filter(|ticket| ticket.guest.is_none_or(|known| known == *guest))?;
    ticket.guest = Some(*guest);
    match action {
        Action::Look => {
            live.pairing = Pairing::Seen;
            Some(Some(done(id, &json!({ "offers": live.offers() }))))
        }
        Action::Join { name, grants } => {
            let grants = tidy(&live, grants);
            let name = letters(&name);
            if grants.is_empty() || name.is_empty() || live.state.phones.len() >= MOST_PHONES {
                return Some(Some(fault(id, Trouble::Invalid)));
            }
            let link = encode(&livra_link::channel::secret().ok()?);
            live.state.keep_phone(Phone { key: key.to_string(), link: link.clone(), name: name.clone(), grants: grants.clone() });
            shared.home.save(&live.state).ok()?;
            live.ticket = None;
            live.wanted = false;
            live.present.insert(key.to_string());
            live.pairing = Pairing::Joined { name, grants };
            *pairing = false;
            Some(Some(done(id, &json!({ "link": link }))))
        }
        _ => None,
    }
}

fn attend(shared: &Shared, number: u32, key: &str, id: u64, action: Action, answers: &mpsc::Sender<Reply>, room: &Arc<Semaphore>) -> Option<Option<Answer>> {
    let mut live = shared.live();
    let grants = live.phone(key)?.grants.clone();
    match action {
        Action::Look => Some(Some(done(id, &json!({ "offers": live.offers(), "grants": grants })))),
        Action::Choose { grants } => {
            let grants = tidy(&live, grants);
            if grants.is_empty() {
                return Some(Some(fault(id, Trouble::Invalid)));
            }
            live.state.phones.iter_mut().find(|phone| phone.key == key)?.grants = grants.clone();
            shared.home.save(&live.state).ok()?;
            Some(Some(done(id, &json!({ "grants": grants }))))
        }
        Action::Leave => {
            live.state.phones.retain(|phone| phone.key != key);
            shared.home.save(&live.state).ok()?;
            live.present.remove(key);
            Some(Some(done(id, &json!({}))))
        }
        Action::Ask { chain, method, params } => {
            let Some(grant) = grants.get(&chain).copied() else { return Some(Some(fault(id, Trouble::NotAllowed))) };
            let Some(node) = live.state.nodes.iter().find(|node| node.chain == chain).cloned() else { return Some(Some(fault(id, Trouble::Unknown))) };
            if matches!(live.health.get(&chain), Some(Ok(health)) if health.syncing) {
                return Some(Some(fault(id, Trouble::Syncing)));
            }
            live.asked += 1;
            live.asked_at = Some(std::time::Instant::now());
            drop(live);
            let (answers, room, key) = (answers.clone(), room.clone(), key.to_string());
            tokio::spawn(async move {
                let Ok(_seat) = room.acquire_owned().await else { return };
                let found = tokio::task::spawn_blocking(move || nodes::ask(&node, grant, &method, &params)).await.unwrap_or(Err(Trouble::Unreachable));
                let answer = match found {
                    Ok(value) => done(id, &raw(value)),
                    Err(trouble) => fault(id, trouble),
                };
                let _ = answers.send(Reply { channel: number, key, answer }).await;
            });
            Some(None)
        }
        Action::Join { .. } => None,
    }
}

fn raw(value: Value) -> Option<Box<RawValue>> {
    to_raw_value(&value).ok()
}

pub async fn watch(shared: Shared) {
    const EVERY: Duration = Duration::from_secs(15);
    loop {
        let looker = shared.clone();
        let _ = tokio::task::spawn_blocking(move || looker.examine_all()).await;
        tokio::select! {
            _ = sleep(EVERY) => {}
            _ = shared.changed.notified() => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Home, Node, Software};
    use livra_link::message::Grant;
    use livra_link::{Invite, Keys, Opening};
    use tokio::net::TcpListener;
    use tokio_tungstenite::accept_hdr_async;
    use tokio_tungstenite::tungstenite::handshake::server::{Request as Asked, Response as Answered};

    const CHAIN: &str = "eip155:31337";

    struct Desk {
        socket: WebSocketStream<TcpStream>,
        number: u32,
    }

    impl Desk {
        async fn open(&mut self) {
            self.number += 1;
            self.socket.send(framed(self.number, OPENED, &[])).await.unwrap();
        }

        async fn hear(&mut self) -> Option<Vec<u8>> {
            loop {
                let Message::Binary(bytes) = self.socket.next().await.unwrap().unwrap() else { continue };
                if bytes[..4] == self.number.to_be_bytes() {
                    return (bytes[4] == DATA).then(|| bytes[HEAD..].to_vec());
                }
            }
        }

        async fn greet(&mut self, invite: &Invite, keys: &Keys) -> Option<Channel> {
            self.open().await;
            let (opening, hello) = Opening::start(invite, keys).unwrap();
            self.socket.send(framed(self.number, DATA, &hello)).await.unwrap();
            opening.finish(&self.hear().await?).ok()
        }

        async fn ask(&mut self, channel: &mut Channel, request: Value) -> Option<Value> {
            for piece in channel.seal(request.to_string().as_bytes()).unwrap() {
                self.socket.send(framed(self.number, DATA, &piece)).await.unwrap();
            }
            loop {
                if let Some(text) = channel.open(&self.hear().await?, 1 << 20).unwrap() {
                    return Some(serde_json::from_slice(&text).unwrap());
                }
            }
        }
    }

    async fn node() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    let mut asked = Vec::new();
                    while !asked.ends_with(b"}") {
                        asked.push(stream.read_u8().await.unwrap());
                    }
                    let text = String::from_utf8(asked).unwrap();
                    let result = if text.contains("eth_syncing") { "false" } else if text.contains("eth_chainId") { "\"0x7a69\"" } else { "\"0x10\"" };
                    let body = format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{result}}}");
                    stream.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
                });
            }
        });
        address
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_phone_joins_and_asks_only_what_was_allowed() {
        let folder = std::env::temp_dir().join(format!("lnc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::env::set_var("LNC_HOME", &folder);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = listener.local_addr().unwrap().to_string();
        std::env::set_var("LNC_SERVER", "http://livra.example");
        let id = encode(&[5; 16]);
        let given = format!("{id}.{}", encode(&[6; 32]));
        let greeting = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            accept_hdr_async(stream, |_: &Asked, mut response: Answered| {
                response.headers_mut().insert("livra-node", given.parse().unwrap());
                Ok(response)
            })
            .await
            .unwrap()
        });
        let shared = Shared::open(Home::open().unwrap()).unwrap();
        let node = node().await.replace("http://", "");
        let (place, reached) = tor::tests::proxy(vec![("livra.example", server), ("node.onion", node)]);
        let address = "http://node.onion:8545".to_string();
        shared
            .change(|state| {
                state.tor = Some(place);
                state.keep_node(Node { chain: CHAIN.into(), software: Software::Ethereum, address });
            })
            .unwrap();
        let looker = shared.clone();
        tokio::task::spawn_blocking(move || looker.examine_all()).await.unwrap();
        tokio::spawn(serve(shared.clone()));
        let mut desk = Desk { socket: greeting.await.unwrap(), number: 0 };
        while shared.live().link != Link::Open {
            sleep(Duration::from_millis(5)).await;
        }
        let reached: Vec<(String, u16)> = reached.try_iter().collect();
        assert!(reached.contains(&("livra.example".into(), 80)) && reached.contains(&("node.onion".into(), 8545)));
        assert_eq!(shared.live().state.place.as_ref().unwrap().id, id);

        let (phone, stranger) = (Keys::create().unwrap(), Keys::create().unwrap());
        let invite = {
            let mut live = shared.live();
            live.wanted = true;
            live.show([5; 16]).unwrap().clone()
        };
        let wrong = Invite { secret: [0; 32], ..invite.clone() };
        assert!(desk.greet(&wrong, &stranger).await.is_none());

        let mut channel = desk.greet(&invite, &phone).await.unwrap();
        let offer = desk.ask(&mut channel, json!({ "id": 1, "kind": "look" })).await.unwrap();
        assert_eq!(offer["done"]["offers"][0], json!({ "chain": CHAIN, "name": "Ethereum (local)", "working": true, "height": 16 }));
        assert!(shared.live().pairing == Pairing::Seen);
        assert!(shared.live().admit(&stranger.public, "other").is_none());
        let joined = desk.ask(&mut channel, json!({ "id": 2, "kind": "join", "name": "Galaxy\u{7}", "grants": { CHAIN: "read", "eip155:5": "full" } })).await.unwrap();
        let link = decode(joined["done"]["link"].as_str().unwrap()).unwrap();
        assert!(shared.live().pairing == Pairing::Joined { name: "Galaxy".into(), grants: Grants::from([(CHAIN.into(), Grant::Read)]) });
        assert!(shared.live().ticket.is_none());

        assert!(desk.greet(&invite, &stranger).await.is_none());
        let known = Invite { secret: link, ..invite.clone() };
        let mut channel = desk.greet(&known, &phone).await.unwrap();
        let ask = |method: &str, params: Value| json!({ "id": 7, "kind": "ask", "chain": CHAIN, "method": method, "params": params });
        assert_eq!(desk.ask(&mut channel, ask("eth_blockNumber", json!([]))).await.unwrap(), json!({ "id": 7, "done": { "result": "0x10" } }));
        assert_eq!(desk.ask(&mut channel, ask("eth_sendRawTransaction", json!(["0x02"]))).await.unwrap()["fault"], "node_not_allowed");
        assert_eq!(desk.ask(&mut channel, ask("eth_accounts", json!([]))).await.unwrap()["fault"], "invalid_request");
        let changed = desk.ask(&mut channel, json!({ "id": 3, "kind": "choose", "grants": { CHAIN: "full" } })).await.unwrap();
        assert_eq!(changed["done"]["grants"][CHAIN], "full");
        assert_eq!(desk.ask(&mut channel, ask("eth_sendRawTransaction", json!(["0x02"]))).await.unwrap()["done"]["result"], "0x10");

        let kept = Home::open().unwrap().load().unwrap();
        assert_eq!((kept.phones.len(), kept.phones[0].name.as_str()), (1, "Galaxy"));
        shared.change(|state| state.phones.clear()).unwrap();
        assert!(desk.hear().await.is_none());
        assert!(desk.greet(&known, &phone).await.is_none());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
