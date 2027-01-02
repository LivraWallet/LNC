mod chains;
mod included;
mod live;
mod nodes;
mod relay;
mod serve;
mod service;
mod state;
mod tor;
mod ui;
mod words;

use live::{Link, Shared};
use state::Home;
use std::fs::File;
use std::io::{self, IsTerminal};
use std::process::ExitCode;
use std::time::Duration;
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;
use tokio::time::sleep;
use words::words;

const HELP: &str = "Livra Node Connector

lnc            open the connector
lnc run        keep connected without the interface
lnc serve      answer another program with the nodes in serve.json
lnc --version  show the version

LNC_HOME       folder where the settings are kept
LNC_SERVER     address of the Livra server";

const FRONT: &str = "front.lock";
const WORK: &str = "work.lock";
const GLANCE: Duration = Duration::from_secs(1);

fn begin(runtime: &Runtime, shared: &Shared) -> [JoinHandle<()>; 2] {
    [runtime.spawn(relay::watch(shared.clone())), runtime.spawn(relay::serve(shared.clone()))]
}

async fn turn(shared: &Shared) -> io::Result<File> {
    loop {
        if let Some(lock) = shared.home.lock(WORK)? {
            return Ok(lock);
        }
        sleep(GLANCE / 4).await;
    }
}

fn free(shared: &Shared) -> io::Result<bool> {
    shared.home.lock(FRONT).map(|lock| lock.is_some())
}

fn front(runtime: &Runtime, shared: Shared) -> io::Result<()> {
    let Some(_front) = shared.home.lock(FRONT)? else {
        println!("{}", words(shared.live().state.language).elsewhere);
        return Ok(());
    };
    let _work = runtime.block_on(turn(&shared))?;
    shared.reload()?;
    begin(runtime, &shared);
    ui::open(shared)
}

fn behind(runtime: &Runtime, shared: Shared) -> io::Result<()> {
    println!("Livra Node Connector {}", env!("CARGO_PKG_VERSION"));
    loop {
        while !free(&shared)? {
            runtime.block_on(sleep(GLANCE));
        }
        let work = runtime.block_on(turn(&shared))?;
        shared.reload()?;
        let tasks = begin(runtime, &shared);
        let mut told = None;
        while free(&shared)? {
            let link = shared.live().link;
            if told != Some(link) {
                match link {
                    Link::Open => println!("connected to Livra, {} nodes, {} phones", shared.live().state.nodes.len(), shared.live().state.phones.len()),
                    Link::Waiting => println!("connection lost, trying again"),
                    Link::Opening | Link::Closed => {}
                }
                told = Some(link);
            }
            runtime.block_on(sleep(GLANCE));
        }
        for task in tasks {
            task.abort();
            let _ = runtime.block_on(task);
        }
        shared.live().link = Link::Closed;
        included::stop();
        drop(work);
    }
}

fn start(run: bool) -> io::Result<()> {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    let shared = Shared::open(Home::open()?)?;
    let runtime = Runtime::new()?;
    let done = if run || !io::stdout().is_terminal() { behind(&runtime, shared) } else { front(&runtime, shared) };
    included::stop();
    runtime.shutdown_background();
    done
}

fn main() -> ExitCode {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let run = match words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => false,
        ["run"] => true,
        ["serve"] => return finish(Home::open().and_then(|home| serve::open(&home))),
        ["--version" | "-V"] => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
    };
    finish(start(run))
}

fn finish(done: io::Result<()>) -> ExitCode {
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
