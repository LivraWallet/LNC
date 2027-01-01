mod art;
mod canvas;

use crate::chains::{Chain, Family, CHAINS};
use crate::included;
use crate::live::{Link, Live, Pairing, Shared, INVITE_LIFE};
use crate::nodes::seal::Print;
use crate::nodes::{self, Health, Trouble, LIKELY};
use crate::service;
use crate::state::{decode, Node, MOST_PHONES};
use crate::tor;
use crate::words::{words, Words, LANGUAGES};
use art::Picture;
use canvas::{blend, wrapped, Canvas, Ink, Screen, AMBER, EDGE, FAINT, GROUND, LIME, MINT, RED, SOFT, SURFACE, TEXT};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use livra_link::message::{Grant, Grants};
use livra_link::Tiles;
use std::collections::HashSet;
use std::io;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const FRAME: Duration = Duration::from_millis(33);
const TURN: f32 = 0.35;
const CHANGE: f32 = 0.45;
const LEAST: (i32, i32) = (64, 22);
const WIDE: i32 = 92;
const MOST_TYPED: usize = 200;
const SEARCH: f32 = 2.2;
const ROOMY: i32 = 26;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Welcome,
    Search,
    Nodes,
    Coin,
    Address(usize),
    Trust(usize, Print),
    Code,
    Done,
    Home,
    Phones,
    Tor,
    Proxy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Start,
    Language,
    Continue,
    Add,
    Search,
    Remove(usize),
    Coin(usize),
    Back,
    Finish,
    Pair,
    Nodes,
    Phones,
    Background,
    Forget(usize),
    Tor,
    TorOwn,
    TorOn,
    TorOff,
    Trust,
    Quit,
}

struct Item {
    choice: Choice,
    label: String,
    detail: String,
}

enum News {
    Found(Vec<Node>),
    Tried(Result<Node, Trouble>),
    Background(bool),
    Tor(Option<String>),
}

struct Ui {
    shared: Shared,
    view: View,
    since: Instant,
    chosen: usize,
    typed: String,
    notice: Option<String>,
    busy: bool,
    before: Option<Canvas>,
    last: Option<Canvas>,
    frames: Vec<Tiles>,
    code: Option<[u8; 32]>,
    code_since: Instant,
    moved: Option<(Picture, Instant)>,
    seen: bool,
    setup: bool,
    background: bool,
    supported: bool,
    asked: (u64, Option<Instant>),
    send: Sender<News>,
    receive: Receiver<News>,
}

fn item(choice: Choice, label: &str) -> Item {
    Item { choice, label: label.to_string(), detail: String::new() }
}

fn host(address: &str) -> &str {
    let bare = address.split_once("://").map_or(address, |(_, rest)| rest);
    let bare = bare.split_once('#').map_or(bare, |(place, _)| place);
    bare.rsplit_once('@').map_or(bare, |(_, host)| host)
}

fn search() -> Vec<Node> {
    let found: Vec<Option<Node>> = std::thread::scope(|scope| {
        let looks: Vec<_> = LIKELY
            .iter()
            .map(|(software, address)| scope.spawn(move || nodes::examine(*software, address).ok().map(|health| Node { chain: health.chain.id.to_string(), software: *software, address: address.to_string() })))
            .collect();
        looks.into_iter().map(|look| look.join().ok().flatten()).collect()
    });
    let mut known = HashSet::new();
    found.into_iter().flatten().filter(|node| known.insert(node.chain.clone())).collect()
}

fn attempt(chain: &Chain, typed: &str) -> Result<Node, Trouble> {
    let (software, address) = nodes::recognize(chain, typed).ok_or(Trouble::Invalid)?;
    let health = nodes::examine(software, &address)?;
    let same = std::mem::discriminant(&health.chain.family) == std::mem::discriminant(&chain.family) && (health.chain.id == chain.id || !health.chain.public);
    same.then(|| Node { chain: health.chain.id.to_string(), software, address }).ok_or(Trouble::NotAllowed)
}

pub fn open(shared: Shared) -> io::Result<()> {
    let mut screen = Screen::open()?;
    let mut ui = Ui::new(shared);
    loop {
        let started = Instant::now();
        ui.hear();
        ui.follow();
        let (width, height) = crossterm::terminal::size()?;
        let canvas = ui.draw(Canvas::new(width, height));
        screen.show(&canvas)?;
        ui.last = Some(canvas);
        while event::poll(FRAME.saturating_sub(started.elapsed()))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Release && !ui.press(key) {
                    return Ok(());
                }
            }
        }
    }
}

impl Ui {
    fn new(shared: Shared) -> Self {
        let (send, receive) = channel();
        let ready = !shared.live().state.nodes.is_empty();
        let now = Instant::now();
        Self {
            shared,
            view: if ready { View::Home } else { View::Welcome },
            since: now,
            chosen: 0,
            typed: String::new(),
            notice: None,
            busy: false,
            before: None,
            last: None,
            frames: Vec::new(),
            code: None,
            code_since: now,
            moved: None,
            seen: false,
            setup: !ready,
            background: service::enabled(),
            supported: service::supported(),
            asked: (0, None),
            send,
            receive,
        }
    }

    fn words(&self) -> &'static Words {
        words(self.shared.live().state.language)
    }

    fn go(&mut self, view: View) {
        self.before = self.last.clone();
        self.view = view;
        self.since = Instant::now();
        self.chosen = 0;
        self.notice = None;
        self.moved = None;
        self.seen = false;
        let mut live = self.shared.live();
        live.wanted = view == View::Code;
        if view == View::Code {
            live.pairing = Pairing::Showing;
        }
    }

    fn work(&mut self, work: impl FnOnce() -> News + Send + 'static) {
        self.busy = true;
        let send = self.send.clone();
        std::thread::spawn(move || {
            let _ = send.send(work());
        });
    }

    fn look(&mut self) {
        self.go(View::Search);
        self.work(|| {
            let started = Instant::now();
            let found = search();
            std::thread::sleep(Duration::from_secs_f32(SEARCH).saturating_sub(started.elapsed()));
            News::Found(found)
        });
    }

    fn keep(&mut self, work: impl FnOnce(&mut crate::state::State)) {
        if let Err(error) = self.shared.change(work) {
            self.notice = Some(error.to_string());
        }
    }

    fn hear(&mut self) {
        while let Ok(news) = self.receive.try_recv() {
            self.busy = false;
            match news {
                News::Found(list) => {
                    self.keep(|state| {
                        for node in list {
                            if !state.nodes.iter().any(|known| known.chain == node.chain) {
                                state.keep_node(node);
                            }
                        }
                    });
                    if self.view == View::Search {
                        self.go(View::Nodes);
                    }
                }
                News::Tried(result) if matches!(self.view, View::Address(_) | View::Trust(..)) => match result {
                    Ok(node) => {
                        self.keep(|state| state.keep_node(node));
                        self.go(View::Nodes);
                        self.notice = Some(self.words().node_added.to_string());
                    }
                    Err(Trouble::Unproven(print)) => {
                        if let View::Address(index) | View::Trust(index, _) = self.view {
                            self.go(View::Trust(index, print));
                        }
                    }
                    Err(trouble) => self.notice = Some(if trouble == Trouble::NotAllowed { self.words().other_coin } else { self.words().trouble(trouble) }.to_string()),
                },
                News::Tried(_) => {}
                News::Tor(Some(place)) if matches!(self.view, View::Tor | View::Proxy) => {
                    self.keep(|state| state.tor = Some(place));
                    if self.view == View::Proxy {
                        self.go(View::Tor);
                    }
                    self.chosen = 0;
                }
                News::Tor(None) if self.view == View::Tor => {
                    self.typed = tor::USUAL[0].to_string();
                    self.go(View::Proxy);
                    self.notice = Some(self.words().tor_missing.to_string());
                }
                News::Tor(None) if self.view == View::Proxy => self.notice = Some(self.words().tor_silent.to_string()),
                News::Tor(_) => {}
                News::Background(done) => {
                    self.background = service::enabled();
                    self.notice = (!done).then(|| self.words().background_failed.to_string());
                }
            }
        }
    }

    fn follow(&mut self) {
        let mut live = self.shared.live();
        if live.asked != self.asked.0 {
            self.asked = (live.asked, Some(Instant::now()));
        }
        if self.view != View::Code {
            return;
        }
        let pairing = live.pairing.clone();
        if let Pairing::Joined { .. } = pairing {
            drop(live);
            self.go(View::Done);
            return;
        }
        let seen = pairing == Pairing::Seen;
        if seen != self.seen {
            self.seen = seen;
            self.moved = seen.then(|| self.frames.first()).flatten().map(|tiles| (Picture::of_code(tiles), Instant::now()));
        }
        let id = live.state.place.as_ref().filter(|_| live.link == Link::Open).and_then(|place| decode(&place.id));
        match id.and_then(|id| live.show(id).cloned()) {
            Some(invite) if self.code != Some(invite.secret) => {
                self.frames = invite.tiles();
                self.code = Some(invite.secret);
                self.code_since = Instant::now();
            }
            Some(_) => {}
            None => {
                self.frames.clear();
                self.code = None;
            }
        }
    }

    fn items(&self, live: &Live, w: &Words) -> Vec<Item> {
        match self.view {
            View::Welcome => vec![item(Choice::Start, w.start), Item { detail: w.name.to_string(), ..item(Choice::Language, w.language) }, self.tor_item(live, w), item(Choice::Quit, w.quit)],
            View::Nodes => {
                let mut list = Vec::new();
                if !live.state.nodes.is_empty() {
                    list.push(item(Choice::Continue, if self.setup { w.proceed } else { w.back }));
                }
                list.push(item(Choice::Add, w.add_node));
                list.push(item(Choice::Search, w.search_again));
                list.extend(live.state.nodes.iter().enumerate().map(|(index, node)| item(Choice::Remove(index), &format!("{} {}", w.remove, node.chain().map_or("", |chain| chain.name)))));
                if live.state.nodes.is_empty() {
                    list.push(item(Choice::Quit, w.quit));
                }
                list
            }
            View::Coin => CHAINS.iter().enumerate().filter(|(_, chain)| chain.public).map(|(index, chain)| item(Choice::Coin(index), chain.name)).chain([item(Choice::Back, w.back)]).collect(),
            View::Done => vec![item(Choice::Finish, w.done)],
            View::Home => {
                let mut list = vec![
                    item(Choice::Pair, if live.state.phones.is_empty() { w.pair_first } else { w.pair_another }),
                    item(Choice::Nodes, w.your_nodes),
                    Item { detail: live.state.phones.len().to_string(), ..item(Choice::Phones, w.phones) },
                ];
                list.push(self.tor_item(live, w));
                if self.supported {
                    list.push(item(Choice::Background, if self.background { w.background_off } else { w.background_on }));
                }
                list.push(item(Choice::Quit, w.quit));
                list
            }
            View::Phones => live.state.phones.iter().enumerate().map(|(index, phone)| Item { detail: self.describe(live, w, &phone.key, &phone.grants), ..item(Choice::Forget(index), &phone.name) }).chain([item(Choice::Back, w.back)]).collect(),
            View::Tor if self.busy => Vec::new(),
            View::Tor if live.state.tor.is_some() => vec![item(Choice::TorOff, w.turn_off), item(Choice::Back, w.back)],
            View::Tor => vec![item(Choice::TorOwn, w.tor_own), item(Choice::TorOn, w.tor_other), item(Choice::Back, w.back)],
            View::Trust(..) if self.busy => Vec::new(),
            View::Trust(..) => vec![item(Choice::Trust, w.trust), item(Choice::Back, w.back)],
            View::Search | View::Address(_) | View::Proxy | View::Code => Vec::new(),
        }
    }

    fn tor_item(&self, live: &Live, w: &Words) -> Item {
        Item { detail: if live.state.tor.is_some() { w.on } else { w.off }.to_string(), ..item(Choice::Tor, w.tor) }
    }

    fn outside(&self) -> View {
        if self.setup {
            View::Welcome
        } else {
            View::Home
        }
    }

    fn describe(&self, live: &Live, w: &Words, key: &str, grants: &Grants) -> String {
        let names: Vec<&str> = grants.keys().filter_map(|chain| crate::chains::find(chain)).map(|chain| chain.name).collect();
        format!("{}  {}", if live.present.contains(key) { w.near } else { w.away }, names.join(", "))
    }

    fn press(&mut self, key: KeyEvent) -> bool {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        if matches!(self.view, View::Address(_) | View::Proxy) {
            self.type_in(key);
            return true;
        }
        let w = self.words();
        let items = self.items(&self.shared.live(), w);
        let count = items.len();
        match key.code {
            KeyCode::Up | KeyCode::Left | KeyCode::BackTab if count > 0 => self.chosen = (self.chosen + count - 1) % count,
            KeyCode::Down | KeyCode::Right | KeyCode::Tab if count > 0 => self.chosen = (self.chosen + 1) % count,
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(found) = items.get(self.chosen) {
                    return self.act(found.choice);
                }
            }
            KeyCode::Esc => match self.view {
                View::Nodes | View::Phones if !self.setup => self.go(View::Home),
                View::Code => self.go(if self.setup { View::Nodes } else { View::Home }),
                View::Coin => self.go(View::Nodes),
                View::Trust(index, _) if !self.busy => self.go(View::Address(index)),
                View::Tor if !self.busy => self.go(self.outside()),
                View::Done => return self.act(Choice::Finish),
                _ => {}
            },
            _ => {}
        }
        true
    }

    fn type_in(&mut self, key: KeyEvent) {
        if self.busy {
            return;
        }
        match key.code {
            KeyCode::Esc => self.go(if self.view == View::Proxy { View::Tor } else { View::Coin }),
            KeyCode::Backspace => {
                self.typed.pop();
                self.notice = None;
            }
            KeyCode::Enter => {
                self.notice = None;
                let typed = self.typed.clone();
                match self.view {
                    View::Address(index) => self.work(move || News::Tried(attempt(&CHAINS[index], &typed))),
                    _ => self.work(move || News::Tor(tor::tidy(&typed).filter(|place| tor::answers(place)))),
                }
            }
            KeyCode::Char(letter) if !key.modifiers.contains(KeyModifiers::CONTROL) && self.typed.len() < MOST_TYPED => {
                self.typed.push(letter);
                self.notice = None;
            }
            _ => {}
        }
    }

    fn act(&mut self, choice: Choice) -> bool {
        match choice {
            Choice::Start | Choice::Search => self.look(),
            Choice::Language => self.keep(|state| {
                let place = LANGUAGES.iter().position(|language| *language == state.language).unwrap_or_default();
                state.language = LANGUAGES[(place + 1) % LANGUAGES.len()];
            }),
            Choice::Continue => self.go(if self.setup { View::Code } else { View::Home }),
            Choice::Add => self.go(View::Coin),
            Choice::Remove(index) => {
                self.keep(|state| {
                    if index < state.nodes.len() {
                        state.nodes.remove(index);
                    }
                });
                self.setup |= self.shared.live().state.nodes.is_empty();
                self.chosen = 0;
            }
            Choice::Coin(index) => {
                self.typed = match CHAINS[index].family {
                    Family::Evm(_) => "http://127.0.0.1:8545",
                    Family::Coin { .. } => "127.0.0.1:50001",
                    Family::Monero => "http://127.0.0.1:18081",
                }
                .to_string();
                self.go(View::Address(index));
            }
            Choice::Back => self.go(match self.view {
                View::Coin => View::Nodes,
                View::Trust(index, _) => View::Address(index),
                View::Tor => self.outside(),
                _ => View::Home,
            }),
            Choice::Tor => self.go(View::Tor),
            Choice::TorOn => self.work(|| {
                let started = Instant::now();
                let found = tor::find();
                std::thread::sleep(Duration::from_secs_f32(SEARCH / 2.0).saturating_sub(started.elapsed()));
                News::Tor(found)
            }),
            Choice::TorOwn => self.keep(|state| state.tor = Some(included::NAME.to_string())),
            Choice::TorOff => self.keep(|state| state.tor = None),
            Choice::Finish => {
                self.setup = false;
                self.go(View::Home);
            }
            Choice::Pair => {
                if self.shared.live().state.phones.len() >= MOST_PHONES {
                    self.notice = Some(self.words().full_list.to_string());
                } else {
                    self.go(View::Code);
                }
            }
            Choice::Nodes => self.go(View::Nodes),
            Choice::Phones => self.go(View::Phones),
            Choice::Background => {
                if !self.busy {
                    self.work(|| News::Background(service::toggle().is_ok()));
                }
            }
            Choice::Forget(index) => {
                self.keep(|state| {
                    if index < state.phones.len() {
                        state.phones.remove(index);
                    }
                });
                self.chosen = 0;
            }
            Choice::Trust => {
                if let View::Trust(index, print) = self.view {
                    let place = self.typed.trim().trim_end_matches('/').split('#').next().unwrap_or_default().to_string();
                    self.work(move || News::Tried(attempt(&CHAINS[index], &format!("{place}#{}", hex::encode(print)))));
                }
            }
            Choice::Quit => return false,
        }
        true
    }

    fn draw(&mut self, mut canvas: Canvas) -> Canvas {
        let w = self.words();
        if canvas.width < LEAST.0 || canvas.height < LEAST.1 {
            let text = w.enlarge;
            canvas.write((canvas.width - text.chars().count() as i32) / 2, canvas.height / 2, text, TEXT);
            return canvas;
        }
        let width = (canvas.width - 4).min(WIDE);
        let left = (canvas.width - width) / 2;
        let seconds = self.since.elapsed().as_secs_f32();
        let shared = self.shared.clone();
        let live = shared.live();
        if self.setup && !matches!(self.view, View::Welcome | View::Tor | View::Proxy) && canvas.height > LEAST.1 + 1 {
            self.steps(&mut canvas, left, w);
        }
        let items = self.items(&live, w);
        match self.view {
            View::Code => self.code(&mut canvas, (left, width), w, &live, seconds),
            _ => self.split(&mut canvas, (left, width), w, &live, &items, seconds),
        }
        drop(live);
        if let Some(before) = self.before.as_ref().filter(|_| seconds < CHANGE) {
            canvas.dissolve(before, seconds / CHANGE);
        } else {
            self.before = None;
        }
        canvas
    }

    fn steps(&self, canvas: &mut Canvas, left: i32, w: &Words) {
        let reached = match self.view {
            View::Code => 1,
            View::Done => 2,
            _ => 0,
        };
        let mut x = left;
        for (index, name) in w.steps.iter().enumerate() {
            let ink = if index <= reached { LIME } else { EDGE };
            canvas.tile(x, 1, ink);
            canvas.write(x + 3, 1, name, if index == reached { TEXT } else { SOFT });
            x += name.chars().count() as i32 + 6;
        }
    }

    fn picture(&self) -> &'static [&'static str] {
        match self.view {
            View::Welcome => art::LOGO,
            View::Search => art::LENS,
            View::Nodes | View::Coin | View::Trust(..) => art::SERVER,
            View::Tor | View::Proxy => art::ONION,
            View::Address(_) if self.notice.is_some() => art::CROSS,
            View::Address(_) => art::SERVER,
            View::Code | View::Phones => art::PHONE,
            View::Done => art::CHECK,
            View::Home => art::MESH,
        }
    }

    fn split(&self, canvas: &mut Canvas, (left, width): (i32, i32), w: &Words, live: &Live, items: &[Item], seconds: f32) {
        let side = 30;
        let center = (left + side / 2, canvas.height / 2);
        let active = self.view == View::Search || self.busy;
        if active {
            art::sweep(canvas, center, seconds);
        } else {
            let recent = self.asked.1.map_or(9.0, |at| at.elapsed().as_secs_f32());
            art::field(canvas, center, (8, 8), if recent < 1.5 { seconds * 4.0 } else { seconds });
        }
        let picture = Picture::of(self.picture());
        let from = match self.view {
            View::Done => Some(Picture::of(art::PHONE)),
            View::Nodes if self.setup => Some(Picture::of(art::LENS)),
            _ => None,
        };
        art::morph(canvas, center, from.as_ref(), &picture, seconds);
        let x = left + side + 4;
        let room = width - side - 4;
        let mut lines: Vec<Line> = Vec::new();
        self.body(&mut lines, w, live, room as usize, seconds);
        let menu = items.iter().map(|item| 1 + i32::from(!item.detail.is_empty() && self.view == View::Phones)).sum::<i32>();
        let total = lines.len() as i32 + if items.is_empty() { 0 } else { menu + 1 };
        let mut y = ((canvas.height - total) / 2).max(3);
        for line in &lines {
            line.draw(canvas, x, y, room, seconds);
            y += 1;
        }
        y += 1;
        for (index, item) in items.iter().enumerate() {
            let chosen = index == self.chosen;
            if chosen {
                canvas.fill(x - 1, y, room + 1, 1, SURFACE);
                canvas.tile(x, y, LIME);
            }
            canvas.title(x + 4, y, &item.label, if chosen { TEXT } else { SOFT });
            if !item.detail.is_empty() {
                if self.view == View::Phones {
                    y += 1;
                    canvas.write(x + 4, y, &item.detail.chars().take(room as usize - 4).collect::<String>(), SOFT);
                } else {
                    canvas.write(x + room - item.detail.chars().count() as i32 - 1, y, &item.detail, LIME);
                }
            }
            y += 1;
        }
        let hint = match self.view {
            View::Address(_) | View::Proxy => w.keys_input,
            View::Phones if self.chosen < live.state.phones.len() => w.keys_remove,
            View::Search => "",
            _ => w.keys_menu,
        };
        canvas.write(left, canvas.height - 2, hint, FAINT);
    }

    fn body(&self, lines: &mut Vec<Line>, w: &Words, live: &Live, room: usize, seconds: f32) {
        let title = |text: &str| Line::title(text);
        match self.view {
            View::Welcome => {
                lines.push(title("Livra Node Connector"));
                lines.extend(wrapped(w.tagline, room).iter().map(|text| Line::text(text, SOFT)));
            }
            View::Search => {
                lines.push(title(w.searching));
                lines.push(Line::blank());
                lines.push(Line::pulse());
            }
            View::Nodes => {
                lines.push(title(w.your_nodes));
                lines.push(Line::blank());
                if live.state.nodes.is_empty() {
                    lines.extend(wrapped(w.no_nodes, room).iter().map(|text| Line::text(text, SOFT)));
                }
                self.nodes(lines, w, live, true);
            }
            View::Coin => lines.push(title(w.which_coin)),
            View::Address(index) => {
                let chain = &CHAINS[index];
                lines.push(title(&format!("{} {}", w.address_of, chain.name)));
                let example = match chain.family {
                    Family::Evm(_) => w.example_evm,
                    Family::Coin { .. } => w.example_coin,
                    Family::Monero => w.example_monero,
                };
                lines.extend(wrapped(example, room).iter().map(|text| Line::text(text, SOFT)));
                self.input(lines, w.checking, room, seconds);
            }
            View::Trust(_, print) => {
                lines.push(title(w.unproven));
                lines.extend(wrapped(w.unproven_body, room).iter().map(|text| Line::text(text, SOFT)));
                lines.push(Line::blank());
                for part in print.chunks(8) {
                    lines.push(Line::text(&part.iter().map(|byte| format!("{byte:02X}")).collect::<Vec<_>>().join(":"), TEXT));
                }
                if self.busy {
                    lines.push(Line::blank());
                    lines.push(Line::text(w.checking, SOFT));
                    lines.push(Line::pulse());
                }
            }
            View::Proxy => {
                lines.push(title(w.tor_address));
                lines.extend(wrapped(w.tor_example, room).iter().map(|text| Line::text(text, SOFT)));
                self.input(lines, w.tor_checking, room, seconds);
            }
            View::Tor => {
                lines.push(title(w.tor));
                if self.busy {
                    lines.push(Line::text(w.tor_checking, SOFT));
                    lines.push(Line::blank());
                    lines.push(Line::pulse());
                } else if let Some(place) = &live.state.tor {
                    let own = place == included::NAME;
                    let joining = own && !included::is_ready();
                    let (ink, text) = if joining && included::is_stuck() { (RED, w.no_link_tor.to_string()) } else if joining { (AMBER, format!("{} {}%", w.tor_joining, included::progress())) } else { (MINT, w.on.to_string()) };
                    lines.push(Line { kind: Kind::Light(ink), text, ink: TEXT, note: (!own).then(|| (place.clone(), SOFT)) });
                    if joining {
                        lines.push(Line::pulse());
                    }
                    lines.push(Line::blank());
                    lines.extend(wrapped(w.tor_on, room).iter().map(|text| Line::text(text, SOFT)));
                } else {
                    lines.extend(wrapped(w.tor_body, room).iter().map(|text| Line::text(text, SOFT)));
                }
            }
            View::Done => {
                if let Pairing::Joined { name, grants } = &live.pairing {
                    lines.extend(wrapped(&format!("{name} {}", w.connected), room).iter().map(|text| title(text)));
                    lines.push(Line::blank());
                    for (chain, grant) in grants {
                        let name = crate::chains::find(chain).map_or("", |chain| chain.name);
                        let what = if *grant == Grant::Full { w.full } else { w.read };
                        lines.push(Line { kind: Kind::Light(MINT), text: name.to_string(), ink: TEXT, note: Some((what.to_string(), SOFT)) });
                    }
                }
            }
            View::Home => {
                let hidden = live.state.tor.is_some();
                let joining = live.state.tor.as_deref() == Some(included::NAME) && !live.state.nodes.is_empty() && !included::is_ready();
                let joined = format!("{} {}%", w.tor_joining, included::progress());
                let (ink, text) = match live.link {
                    _ if joining && included::is_stuck() => (RED, w.no_link_tor),
                    _ if joining => (AMBER, joined.as_str()),
                    Link::Open => (MINT, if hidden { w.online_tor } else { w.online }),
                    Link::Waiting => (RED, if hidden { w.no_link_tor } else { w.no_link }),
                    Link::Opening | Link::Closed => (AMBER, w.opening),
                };
                lines.push(title("Livra Node Connector"));
                lines.push(Line { kind: Kind::Light(ink), text: text.to_string(), ink: TEXT, note: None });
                if live.asked > 0 {
                    lines.push(Line::text(&format!("{} {}", live.asked, w.requests), SOFT));
                }
                lines.push(Line::blank());
                self.nodes(lines, w, live, false);
            }
            View::Phones => {
                lines.push(title(w.phones));
                if live.state.phones.is_empty() {
                    lines.push(Line::blank());
                    lines.push(Line::text(w.no_phones, SOFT));
                }
            }
            View::Code => {}
        }
        if let Some(notice) = &self.notice {
            lines.push(Line::blank());
            let ink = if matches!(self.view, View::Nodes) { MINT } else { RED };
            lines.extend(wrapped(notice, room).iter().map(|text| Line::text(text, ink)));
        }
    }

    fn input(&self, lines: &mut Vec<Line>, checking: &str, room: usize, seconds: f32) {
        lines.push(Line::blank());
        let visible: String = self.typed.chars().rev().take(room - 5).collect::<Vec<_>>().into_iter().rev().collect();
        lines.push(Line { kind: Kind::Input { blink: !self.busy && seconds % 1.0 < 0.55 }, text: visible, ink: TEXT, note: None });
        lines.push(Line::blank());
        if self.busy {
            lines.push(Line::text(checking, SOFT));
            lines.push(Line::pulse());
        }
    }

    fn nodes(&self, lines: &mut Vec<Line>, w: &Words, live: &Live, address: bool) {
        for node in &live.state.nodes {
            let (ink, note) = match live.health.get(&node.chain) {
                Some(Ok(Health { syncing: false, height, .. })) => (MINT, format!("{} {height}", w.block)),
                Some(Ok(_)) => (AMBER, w.syncing.to_string()),
                Some(Err(_)) => (RED, w.away.to_string()),
                None => (AMBER, w.waiting.to_string()),
            };
            lines.push(Line { kind: Kind::Light(ink), text: node.chain().map_or("", |chain| chain.name).to_string(), ink: TEXT, note: Some((note, ink)) });
            if address {
                lines.push(Line::text(&format!("   {}", host(&node.address)), SOFT));
            }
        }
    }

    fn code(&self, canvas: &mut Canvas, (left, width): (i32, i32), w: &Words, live: &Live, seconds: f32) {
        let text = 34;
        let large = canvas.height >= art::code_size(true).1 && width >= art::code_size(true).0 + text;
        let (across, down) = art::code_size(large);
        let used = across + 4 + text;
        let corner = (left + (width - used).max(0) / 2, (canvas.height - down) / 2);
        let center = (corner.0 + across / 2, canvas.height / 2);
        let x = corner.0 + across + 4;
        let room = (left + width - x).min(text + 6) as usize;
        let mut lines = Vec::new();
        if self.seen {
            art::field(canvas, center, (11, 9), seconds);
            let (from, at) = self.moved.as_ref().map_or((None, seconds), |(from, at)| (Some(from), at.elapsed().as_secs_f32()));
            art::morph(canvas, center, from, &Picture::of(art::PHONE), at);
            lines.extend(wrapped(w.seen, room).iter().map(|text| Line::title(text)));
            lines.extend(wrapped(w.seen_body, room).iter().map(|text| Line::text(text, SOFT)));
            lines.push(Line::blank());
            lines.push(Line::pulse());
        } else if self.frames.is_empty() {
            art::sweep(canvas, center, seconds);
            art::morph(canvas, center, None, &Picture::of(art::LOGO), seconds);
            let waiting = live.link == Link::Waiting;
            let joining = live.state.tor.as_deref() == Some(included::NAME) && !included::is_ready();
            lines.extend(wrapped(if joining && !included::is_stuck() { w.tor_joining } else if joining || waiting && live.state.tor.is_some() { w.no_link_tor } else if waiting { w.no_link } else { w.opening }, room).iter().map(|text| Line::title(text)));
            lines.push(Line::blank());
            lines.push(Line::pulse());
        } else {
            let shown = self.code_since.elapsed().as_secs_f32();
            let place = (shown / TURN) as usize % self.frames.len();
            art::code(canvas, corner, &self.frames[place], large, shown / 0.5);
            lines.push(Line::title(w.pair_title));
            lines.push(Line::blank());
            for (index, step) in w.pair_steps.iter().enumerate() {
                if index > 0 && canvas.height >= ROOMY {
                    lines.push(Line::blank());
                }
                for (row, text) in wrapped(step, room - 4).iter().enumerate() {
                    lines.push(Line { kind: if row == 0 { Kind::Number(index + 1) } else { Kind::Number(0) }, text: text.clone(), ink: TEXT, note: None });
                }
            }
            lines.push(Line::blank());
            lines.push(Line { kind: Kind::Parts { at: place, of: self.frames.len() }, text: String::new(), ink: TEXT, note: None });
            if let Some(ticket) = &live.ticket {
                let rest = INVITE_LIFE.saturating_sub(ticket.born.elapsed()).as_secs();
                lines.push(Line::blank());
                lines.push(Line::text(&format!("{} {}:{:02}", w.renews, rest / 60, rest % 60), SOFT));
            }
        }
        let y = (canvas.height - lines.len() as i32) / 2;
        for (index, line) in lines.iter().enumerate() {
            line.draw(canvas, x, y + index as i32, room as i32, seconds);
        }
        if canvas.height > down + 3 {
            canvas.write(left, canvas.height - 1, &format!("Esc  {}", w.back), FAINT);
        }
    }
}

enum Kind {
    Plain,
    Title,
    Light(Ink),
    Number(usize),
    Input { blink: bool },
    Parts { at: usize, of: usize },
    Pulse,
}

struct Line {
    kind: Kind,
    text: String,
    ink: Ink,
    note: Option<(String, Ink)>,
}

impl Line {
    fn new(kind: Kind, text: &str, ink: Ink) -> Self {
        Self { kind, text: text.to_string(), ink, note: None }
    }

    fn title(text: &str) -> Self {
        Self::new(Kind::Title, text, TEXT)
    }

    fn text(text: &str, ink: Ink) -> Self {
        Self::new(Kind::Plain, text, ink)
    }

    fn blank() -> Self {
        Self::text("", TEXT)
    }

    fn pulse() -> Self {
        Self::new(Kind::Pulse, "", TEXT)
    }

    fn draw(&self, canvas: &mut Canvas, x: i32, y: i32, room: i32, seconds: f32) {
        match self.kind {
            Kind::Plain => canvas.write(x, y, &self.text, self.ink),
            Kind::Title => canvas.title(x, y, &self.text, self.ink),
            Kind::Light(ink) => {
                let breath = 0.72 + 0.28 * (seconds * 2.4).sin();
                canvas.tile(x, y, blend(GROUND, ink, breath));
                canvas.write(x + 4, y, &self.text, self.ink);
            }
            Kind::Number(number) => {
                if number > 0 {
                    canvas.fill(x, y, 3, 1, LIME);
                    canvas.title(x + 1, y, &number.to_string(), GROUND);
                }
                canvas.write(x + 5, y, &self.text, self.ink);
            }
            Kind::Input { blink } => {
                canvas.fill(x, y, room, 1, SURFACE);
                canvas.write(x + 1, y, &self.text, self.ink);
                if blink {
                    canvas.fill(x + 1 + self.text.chars().count() as i32, y, 1, 1, LIME);
                }
            }
            Kind::Parts { at, of } => {
                for part in 0..of {
                    canvas.tile(x + part as i32 * 3, y, if part == at { LIME } else { EDGE });
                }
            }
            Kind::Pulse => art::pulse(canvas, x, y, 12, seconds),
        }
        if let Some((note, ink)) = &self.note {
            canvas.write(x + room - note.chars().count() as i32 - 1, y, note, *ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::host;

    #[test]
    fn a_login_is_never_shown() {
        assert_eq!(host("http://ana:secret@10.0.0.2:8545"), "10.0.0.2:8545");
        assert_eq!(host("127.0.0.1:50001"), "127.0.0.1:50001");
    }
}
