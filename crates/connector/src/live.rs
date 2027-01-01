use crate::included;
use crate::nodes::{self, Health, Trouble};
use crate::state::{Home, Node, Phone, State};
use crate::tor;
use livra_link::message::{Grants, Offer};
use livra_link::{Invite, Keys};
use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

pub const INVITE_LIFE: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Closed,
    Opening,
    Open,
    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pairing {
    Showing,
    Seen,
    Joined { name: String, grants: Grants },
}

pub struct Ticket {
    pub invite: Invite,
    pub born: Instant,
    pub guest: Option<[u8; 32]>,
}

pub struct Live {
    pub state: State,
    pub link: Link,
    pub health: HashMap<String, Result<Health, Trouble>>,
    pub wanted: bool,
    pub ticket: Option<Ticket>,
    pub pairing: Pairing,
    pub present: HashSet<String>,
    pub asked: u64,
    pub asked_at: Option<Instant>,
}

#[derive(Clone)]
pub struct Shared {
    pub home: Home,
    live: Arc<Mutex<Live>>,
    pub changed: Arc<Notify>,
}

impl Shared {
    pub fn open(home: Home) -> io::Result<Self> {
        let state = home.load()?;
        included::keep_in(home.folder("tor"));
        tor::choose(state.tor.clone());
        let live = Live { state, link: Link::Closed, health: HashMap::new(), wanted: false, ticket: None, pairing: Pairing::Showing, present: HashSet::new(), asked: 0, asked_at: None };
        Ok(Self { home, live: Arc::new(Mutex::new(live)), changed: Arc::default() })
    }

    pub fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn change<T>(&self, work: impl FnOnce(&mut State) -> T) -> io::Result<T> {
        let mut live = self.live();
        let done = work(&mut live.state);
        self.home.save(&live.state)?;
        tor::choose(live.state.tor.clone());
        drop(live);
        self.changed.notify_waiters();
        Ok(done)
    }

    pub fn reload(&self) -> io::Result<()> {
        let state = self.home.load()?;
        tor::choose(state.tor.clone());
        self.live().state = state;
        Ok(())
    }

    pub fn examine_all(&self) {
        let nodes = self.live().state.nodes.clone();
        std::thread::scope(|scope| {
            for node in &nodes {
                scope.spawn(move || {
                    let found = nodes::examine(node.software, &node.address).and_then(|health| (health.chain.id == node.chain).then_some(health).ok_or(Trouble::Unknown));
                    self.live().health.insert(node.chain.clone(), found);
                });
            }
        });
    }
}

impl Live {
    pub fn offers(&self) -> Vec<Offer> {
        let describe = |node: &Node| {
            let health = self.health.get(&node.chain).copied();
            let chain = node.chain()?;
            Some(Offer { chain: node.chain.clone(), name: chain.name.to_string(), working: matches!(health, Some(Ok(Health { syncing: false, .. }))), height: health.and_then(Result::ok).map(|health| health.height) })
        };
        self.state.nodes.iter().filter_map(describe).collect()
    }

    pub fn phone(&self, key: &str) -> Option<&Phone> {
        self.state.phones.iter().find(|phone| phone.key == key)
    }

    pub fn show(&mut self, id: [u8; 16]) -> Option<&Invite> {
        let fresh = self.ticket.as_ref().is_some_and(|ticket| ticket.invite.id == id && (ticket.guest.is_some() || ticket.born.elapsed() < INVITE_LIFE));
        if !fresh {
            let key = self.state.keys()?.public;
            let secret = livra_link::channel::secret().ok()?;
            self.ticket = Some(Ticket { invite: Invite { id, key, secret }, born: Instant::now(), guest: None });
        }
        self.ticket.as_ref().map(|ticket| &ticket.invite)
    }

    pub fn admit(&self, guest: &[u8; 32], name: &str) -> Option<([u8; 32], bool)> {
        if let Some(ticket) = self.ticket.as_ref().filter(|ticket| self.wanted && ticket.born.elapsed() < INVITE_LIFE && ticket.guest.is_none_or(|known| known == *guest)) {
            if self.phone(name).is_none() {
                return Some((ticket.invite.secret, true));
            }
        }
        self.phone(name).and_then(|phone| crate::state::decode(&phone.link)).map(|link| (link, false))
    }

    pub fn keys(&self) -> Option<Keys> {
        self.state.keys()
    }
}
