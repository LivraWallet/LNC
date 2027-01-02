use crate::chains::{self, Chain};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use livra_link::message::Grants;
use livra_link::Keys;
use serde::{Deserialize, Serialize};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use zeroize::Zeroize;

pub const MOST_PHONES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Pt,
    En,
    Es,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Software {
    Ethereum,
    Electrum,
    Esplora,
    Core,
    Monero,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub chain: String,
    pub software: Software,
    pub address: String,
}

impl Node {
    pub fn chain(&self) -> Option<&'static Chain> {
        chains::find(&self.chain)
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    pub key: String,
    pub link: String,
    pub name: String,
    pub grants: Grants,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub id: String,
    pub token: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct State {
    private: String,
    public: String,
    pub language: Language,
    #[serde(default)]
    pub tor: Option<String>,
    #[serde(default)]
    pub place: Option<Place>,
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub phones: Vec<Phone>,
}

pub fn encode(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn decode<const N: usize>(text: &str) -> Option<[u8; N]> {
    URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}

fn preferred() -> Language {
    let text = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty())).unwrap_or_default();
    match text.get(..2) {
        Some("pt") => Language::Pt,
        Some("es") => Language::Es,
        _ => Language::En,
    }
}

impl State {
    fn create() -> io::Result<Self> {
        let keys = Keys::create().map_err(io::Error::other)?;
        Ok(Self { private: encode(&keys.private), public: encode(&keys.public), language: preferred(), tor: None, place: None, nodes: Vec::new(), phones: Vec::new() })
    }

    pub fn keys(&self) -> Option<Keys> {
        Some(Keys { private: decode(&self.private)?, public: decode(&self.public)? })
    }

    pub fn keep_node(&mut self, node: Node) {
        match self.nodes.iter_mut().find(|known| known.chain == node.chain) {
            Some(known) => *known = node,
            None => self.nodes.push(node),
        }
    }

    pub fn keep_phone(&mut self, phone: Phone) {
        self.phones.retain(|known| known.key != phone.key);
        self.phones.push(phone);
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.private.zeroize();
    }
}

#[derive(Clone)]
pub struct Home(PathBuf);

fn private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

impl Home {
    pub fn open() -> io::Result<Self> {
        let variable = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
        let base = variable("LNC_HOME")
            .or_else(|| variable("XDG_CONFIG_HOME").map(|path| path.join("livra-node-connector")))
            .or_else(|| variable("APPDATA").map(|path| path.join("Livra Node Connector")))
            .or_else(|| variable("HOME").map(|path| path.join(".config/livra-node-connector")))
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
        fs::create_dir_all(&base)?;
        #[cfg(unix)]
        fs::set_permissions(&base, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
        Ok(Self(base))
    }

    pub fn folder(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    pub fn service(&self) -> io::Result<Vec<u8>> {
        fs::read(self.0.join("serve.json"))
    }

    fn file(&self) -> PathBuf {
        self.0.join("connector.json")
    }

    pub fn load(&self) -> io::Result<State> {
        match fs::read(self.file()) {
            Ok(text) => {
                let state: State = serde_json::from_slice(&text)?;
                state.keys().map(|_| state).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "the key could not be read"))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let state = State::create()?;
                self.save(&state)?;
                Ok(state)
            }
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, state: &State) -> io::Result<()> {
        let draft = self.0.join("connector.new");
        let _ = fs::remove_file(&draft);
        let mut file = private(&draft)?;
        file.write_all(&serde_json::to_vec_pretty(state)?)?;
        file.sync_all()?;
        fs::rename(draft, self.file())
    }

    pub fn lock(&self, name: &str) -> io::Result<Option<File>> {
        let file = private(&self.0.join(name))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(error)) => Err(error),
        }
    }
}
