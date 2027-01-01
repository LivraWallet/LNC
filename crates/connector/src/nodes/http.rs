use super::{Outcome, Trouble};
use crate::tor;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::Duration;
use ureq::{Agent, Body, Proxy};

const PATIENCE: Duration = Duration::from_secs(60);
const KNOCK: Duration = Duration::from_secs(4);
const MOST: u64 = 48 * 1024 * 1024;

static AGENT: LazyLock<Agent> = LazyLock::new(|| agent(KNOCK, None));
static HIDDEN: Mutex<Option<(String, Agent)>> = Mutex::new(None);

fn agent(knock: Duration, proxy: Option<Proxy>) -> Agent {
    Agent::config_builder().timeout_global(Some(PATIENCE)).timeout_connect(Some(knock)).http_status_as_error(false).max_redirects(0).proxy(proxy).build().into()
}

fn agent_for(address: &str) -> Outcome<Agent> {
    if !tor::is_onion(address) {
        return Ok(AGENT.clone());
    }
    let place = tor::place().ok_or(Trouble::Unreachable)?;
    let mut hidden = HIDDEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, agent)) = hidden.as_ref().filter(|(known, _)| *known == place) {
        return Ok(agent.clone());
    }
    let proxy = Proxy::new(&format!("socks5h://{place}")).map_err(|_| Trouble::Unreachable)?;
    let made = agent(tor::PATIENCE, Some(proxy));
    *hidden = Some((place, made.clone()));
    Ok(made)
}

fn parted(address: &str) -> (String, Option<String>) {
    let Some((scheme, rest)) = address.split_once("://") else { return (address.to_string(), None) };
    let (place, path) = rest.split_once('/').map_or((rest, String::new()), |(place, path)| (place, format!("/{path}")));
    match place.rsplit_once('@') {
        Some((login, host)) => (format!("{scheme}://{host}{path}"), Some(format!("Basic {}", STANDARD.encode(login)))),
        None => (address.to_string(), None),
    }
}

fn answer(sent: Result<ureq::http::Response<Body>, ureq::Error>) -> Outcome<(u16, Vec<u8>)> {
    let mut response = sent.map_err(|_| Trouble::Unreachable)?;
    let body = response.body_mut().with_config().limit(MOST).read_to_vec().map_err(|_| Trouble::Unreachable)?;
    Ok((response.status().as_u16(), body))
}

pub fn get(address: &str, path: &str) -> Outcome<(u16, Vec<u8>)> {
    let (address, login) = parted(address);
    let mut request = agent_for(&address)?.get(format!("{address}/{path}"));
    if let Some(login) = login {
        request = request.header("authorization", login);
    }
    answer(request.call())
}

pub fn post(address: &str, path: &str, kind: &str, body: &[u8]) -> Outcome<(u16, Vec<u8>)> {
    let (address, login) = parted(address);
    let agent = agent_for(&address)?;
    let target = if path.is_empty() { address } else { format!("{address}/{path}") };
    let mut request = agent.post(target).header("content-type", kind);
    if let Some(login) = login {
        request = request.header("authorization", login);
    }
    answer(request.send(body))
}

#[cfg(test)]
mod tests {
    use super::parted;

    #[test]
    fn a_login_leaves_the_address() {
        assert_eq!(parted("http://ana:x@host:8545/rpc"), ("http://host:8545/rpc".into(), Some("Basic YW5hOng=".into())));
        assert_eq!(parted("http://host:8545"), ("http://host:8545".into(), None));
    }
}
