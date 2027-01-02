use crate::chains::{Chain, Family};
use crate::nodes::{self, Outcome, Trouble};
use crate::state::{Home, Node};
use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, CONTENT_TYPE};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use livra_link::message::Grant;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tokio::task::spawn_blocking;
use tokio::time::sleep;

const GLANCE: Duration = Duration::from_secs(15);
const MOST_BODY: usize = 2 * 1024 * 1024;
const TOGETHER: usize = 32;
const TEXT: &str = "text/plain; charset=utf-8";
const JSON: &str = "application/json";
const BINARY: &str = "application/octet-stream";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    listen: SocketAddr,
    token: String,
    nodes: Vec<Node>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Ready(u64),
    Syncing(u64),
    Away,
    Other,
}

impl Shape {
    fn of(node: &Node, chain: &Chain) -> Self {
        match nodes::examine(node.software, &node.address) {
            Ok(health) if health.chain != chain => Self::Other,
            Ok(health) if health.syncing => Self::Syncing(health.height),
            Ok(health) => Self::Ready(health.height),
            Err(Trouble::Unknown) => Self::Other,
            Err(_) => Self::Away,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Ready(_) => "ready",
            Self::Syncing(_) => "syncing",
            Self::Away => "unreachable",
            Self::Other => "wrong_network",
        }
    }

    fn height(self) -> Option<u64> {
        match self {
            Self::Ready(height) | Self::Syncing(height) => Some(height),
            Self::Away | Self::Other => None,
        }
    }
}

struct Post {
    name: String,
    node: Node,
    chain: &'static Chain,
    shape: RwLock<Shape>,
}

impl Post {
    fn shape(&self) -> Shape {
        *self.shape.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn look(&self) {
        let now = Shape::of(&self.node, self.chain);
        let before = std::mem::replace(&mut *self.shape.write().unwrap_or_else(PoisonError::into_inner), now);
        if now.word() != before.word() {
            println!("{}: {}", self.name, now.word());
        }
    }
}

struct Desk {
    token: Vec<u8>,
    posts: Vec<Arc<Post>>,
    turns: Arc<Semaphore>,
}

fn named(chain: &Chain) -> String {
    chain.name.to_ascii_lowercase().split(|letter: char| !letter.is_ascii_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join("-")
}

impl Desk {
    fn new(token: &str, nodes: Vec<Node>) -> Option<Self> {
        let token = hex::decode(token).ok().filter(|token| token.len() == 32)?;
        let mut posts: Vec<Arc<Post>> = Vec::new();
        for node in nodes {
            let chain = node.chain().filter(|chain| !matches!(chain.family, Family::Evm(_)))?;
            let name = named(chain);
            if posts.iter().any(|post| post.name == name) {
                return None;
            }
            posts.push(Arc::new(Post { name, node, chain, shape: RwLock::new(Shape::Away) }));
        }
        (!posts.is_empty()).then(|| Self { token, posts, turns: Arc::new(Semaphore::new(TOGETHER)) })
    }

    fn knows(&self, headers: &HeaderMap) -> bool {
        let given = headers.get(AUTHORIZATION).and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer ")).unwrap_or_default();
        Sha256::digest(given).iter().zip(&self.token).fold(0, |difference, (left, right)| difference | (left ^ right)) == 0
    }

    fn summary(&self) -> Response {
        let ready = self.posts.iter().all(|post| matches!(post.shape(), Shape::Ready(_)));
        let list: serde_json::Map<String, Value> = self.posts.iter().map(|post| (post.name.clone(), json!({ "status": post.shape().word(), "height": post.shape().height() }))).collect();
        reply(if ready { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE }, JSON, Value::from(list).to_string())
    }
}

fn reply(status: StatusCode, kind: &'static str, body: impl Into<Body>) -> Response {
    (status, [(CONTENT_TYPE, kind)], body.into()).into_response()
}

fn trouble(trouble: Trouble) -> Response {
    let status = match trouble {
        Trouble::Invalid => StatusCode::BAD_REQUEST,
        Trouble::NotAllowed => StatusCode::FORBIDDEN,
        Trouble::Unsupported => StatusCode::NOT_IMPLEMENTED,
        Trouble::Syncing => StatusCode::SERVICE_UNAVAILABLE,
        Trouble::Unreachable | Trouble::Unknown | Trouble::Unproven(_) => StatusCode::BAD_GATEWAY,
    };
    let word = if trouble == Trouble::Unsupported { "unsupported_request" } else { trouble.code() };
    reply(status, TEXT, word)
}

fn work(post: &Post, method: &Method, path: &str, body: &[u8]) -> Outcome<Response> {
    if post.chain.family == Family::Monero {
        let kind = if path.ends_with(".bin") { BINARY } else { JSON };
        return nodes::pass(&post.node, path, body).map(|answer| reply(StatusCode::OK, kind, answer));
    }
    if *method == Method::GET {
        let plain = matches!(path, "block-height/0" | "blocks/tip/height");
        return Ok(match nodes::read(&post.node, path)? {
            Some(text) => reply(StatusCode::OK, if plain { TEXT } else { JSON }, text),
            None => reply(StatusCode::NOT_FOUND, TEXT, "not_found"),
        });
    }
    let raw = std::str::from_utf8(body).map_err(|_| Trouble::Invalid)?.trim();
    if *method != Method::POST || path != "tx" {
        return Err(Trouble::Invalid);
    }
    let answer = nodes::ask(&post.node, Grant::Full, "send", &[json!(raw)])?;
    Ok(match answer["error"]["message"].as_str() {
        Some(message) => reply(StatusCode::BAD_REQUEST, TEXT, message.to_string()),
        None => reply(StatusCode::OK, TEXT, "accepted"),
    })
}

async fn answer(State(desk): State<Arc<Desk>>, request: Request) -> Response {
    let (head, body) = request.into_parts();
    if !desk.knows(&head.headers) {
        return reply(StatusCode::UNAUTHORIZED, TEXT, "unauthorized");
    }
    let whole = head.uri.path().trim_start_matches('/');
    if whole == "health" && head.method == Method::GET {
        return desk.summary();
    }
    let (name, path) = whole.split_once('/').unwrap_or((whole, ""));
    let Some(post) = desk.posts.iter().find(|post| post.name == name).cloned() else {
        return reply(StatusCode::NOT_FOUND, TEXT, "unknown_network");
    };
    match post.shape() {
        Shape::Ready(_) => {}
        Shape::Syncing(_) => return trouble(Trouble::Syncing),
        Shape::Away | Shape::Other => return trouble(Trouble::Unreachable),
    }
    let Ok(body) = to_bytes(body, MOST_BODY).await else {
        return reply(StatusCode::PAYLOAD_TOO_LARGE, TEXT, "too_large");
    };
    let Ok(turn) = desk.turns.clone().acquire_owned().await else {
        return trouble(Trouble::Unreachable);
    };
    let path = path.to_string();
    let done = spawn_blocking(move || {
        let _turn = turn;
        work(&post, &head.method, &path, &body)
    });
    done.await.unwrap_or(Err(Trouble::Unreachable)).unwrap_or_else(trouble)
}

async fn watch(post: Arc<Post>) {
    loop {
        let here = post.clone();
        let _ = spawn_blocking(move || here.look()).await;
        sleep(GLANCE).await;
    }
}

pub fn open(home: &Home) -> io::Result<()> {
    let wrong = |text: &str| io::Error::new(io::ErrorKind::InvalidData, format!("serve.json: {text}"));
    let plan: Plan = serde_json::from_slice(&home.service()?).map_err(|error| wrong(&error.to_string()))?;
    let desk = Desk::new(&plan.token, plan.nodes).ok_or_else(|| wrong("the token or the nodes are not valid"))?;
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    tokio::runtime::Runtime::new()?.block_on(async {
        let listener = TcpListener::bind(plan.listen).await?;
        println!("Livra Node Connector {} at {}", env!("CARGO_PKG_VERSION"), plan.listen);
        for post in &desk.posts {
            tokio::spawn(watch(post.clone()));
        }
        axum::serve(listener, Router::new().fallback(answer).with_state(Arc::new(desk))).await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chains::CHAINS;
    use crate::state::Software;

    const TOKEN: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    fn node(chain: usize, software: Software) -> Node {
        Node { chain: CHAINS[chain].id.into(), software, address: "127.0.0.1:1".into() }
    }

    #[test]
    fn only_the_right_token_opens_the_desk() {
        let desk = Desk::new(TOKEN, vec![node(2, Software::Electrum)]).unwrap();
        let with = |value: &str| HeaderMap::from_iter([(AUTHORIZATION, value.parse().unwrap())]);
        assert!(desk.knows(&with("Bearer abc")));
        for value in ["Bearer abd", "Bearer ", "abc", "Basic abc"] {
            assert!(!desk.knows(&with(value)), "{value}");
        }
        assert!(!desk.knows(&HeaderMap::new()));
    }

    #[test]
    fn each_network_has_one_node_and_its_own_name() {
        let desk = Desk::new(TOKEN, vec![node(1, Software::Core), node(2, Software::Electrum), node(3, Software::Monero), node(6, Software::Electrum)]).unwrap();
        assert_eq!(desk.posts.iter().map(|post| post.name.as_str()).collect::<Vec<_>>(), ["bitcoin", "litecoin", "monero", "litecoin-regtest"]);
        assert!(Desk::new(TOKEN, vec![node(2, Software::Electrum), node(2, Software::Esplora)]).is_none());
        assert!(Desk::new(TOKEN, vec![node(0, Software::Ethereum)]).is_none());
        assert!(Desk::new("abc", vec![node(2, Software::Electrum)]).is_none());
        assert!(Desk::new(TOKEN, Vec::new()).is_none());
    }
}
