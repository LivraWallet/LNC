use arti_client::config::TorClientConfigBuilder;
use arti_client::TorClient;
use futures_util::StreamExt;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;
use tokio::io::{copy_bidirectional, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};

pub const NAME: &str = "included";
const PAUSE: Duration = Duration::from_secs(5);
const GREETING: Duration = Duration::from_secs(10);
const READY: u32 = 100;
const STUCK: u32 = 1000;
const VERSION: u8 = 5;
const REACHED: [u8; 10] = [VERSION, 0, 0, 1, 0, 0, 0, 0, 0, 0];
const MISSED: [u8; 10] = [VERSION, 4, 0, 1, 0, 0, 0, 0, 0, 0];

struct Running {
    place: String,
    progress: Arc<AtomicU32>,
    stop: oneshot::Sender<()>,
}

static FOLDER: OnceLock<PathBuf> = OnceLock::new();
static RUNNING: Mutex<Option<Running>> = Mutex::new(None);

fn running() -> MutexGuard<'static, Option<Running>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn keep_in(folder: PathBuf) {
    let _ = FOLDER.set(folder);
}

pub fn place() -> Option<String> {
    let mut running = running();
    if let Some(known) = running.as_ref().filter(|known| !known.stop.is_closed()) {
        return Some(known.place.clone());
    }
    let folder = FOLDER.get()?.clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    listener.set_nonblocking(true).ok()?;
    let place = listener.local_addr().ok()?.to_string();
    let progress = Arc::new(AtomicU32::new(0));
    let (stop, stopped) = oneshot::channel();
    let told = progress.clone();
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().ok()?;
    let work = move || {
        runtime.block_on(async {
            tokio::select! {
                _ = stopped => {}
                _ = open(listener, &folder, told) => {}
            }
        });
        runtime.shutdown_background();
    };
    std::thread::Builder::new().name("tor".into()).spawn(work).ok()?;
    *running = Some(Running { place: place.clone(), progress, stop });
    Some(place)
}

fn told() -> u32 {
    running().as_ref().map_or(0, |known| if known.stop.is_closed() { STUCK } else { known.progress.load(Ordering::Relaxed) })
}

pub fn progress() -> u32 {
    told() % STUCK
}

pub fn is_ready() -> bool {
    told() == READY
}

pub fn is_stuck() -> bool {
    told() >= STUCK
}

pub fn stop() {
    if let Some(known) = running().take() {
        let _ = known.stop.send(());
    }
}

async fn open(listener: std::net::TcpListener, folder: &Path, progress: Arc<AtomicU32>) -> io::Result<()> {
    let listener = TcpListener::from_std(listener)?;
    let config = TorClientConfigBuilder::from_directories(folder.join("state"), folder.join("cache")).build().map_err(io::Error::other)?;
    let client = TorClient::builder().config(config).create_unbootstrapped().map_err(io::Error::other)?;
    let mut events = client.bootstrap_events();
    let joining = async {
        while client.bootstrap().await.is_err() {
            sleep(PAUSE).await;
        }
        std::future::pending::<()>().await;
    };
    let telling = async {
        while let Some(status) = events.next().await {
            let share = if status.ready_for_traffic() { READY } else { ((status.as_frac() * READY as f32) as u32).min(READY - 1) };
            let stuck = if share < READY && status.blocked().is_some() { STUCK } else { 0 };
            progress.store(stuck + share, Ordering::Relaxed);
        }
        std::future::pending::<()>().await;
    };
    let tor = client.clone();
    let serving = serve(listener, move |host, port| {
        let tor = tor.clone();
        async move { tor.connect((host.as_str(), port)).await.ok() }
    });
    tokio::select! {
        done = serving => done,
        () = joining => Ok(()),
        () = telling => Ok(()),
    }
}

async fn asked(stream: &mut TcpStream) -> io::Result<Option<(String, u16)>> {
    let mut head = [0; 2];
    stream.read_exact(&mut head).await?;
    stream.read_exact(&mut vec![0; usize::from(head[1])]).await?;
    stream.write_all(&[VERSION, 0]).await?;
    let mut request = [0; 5];
    stream.read_exact(&mut request).await?;
    if head[0] != VERSION || request[..2] != [VERSION, 1] || request[3] != 3 {
        return Ok(None);
    }
    let mut name = vec![0; usize::from(request[4])];
    stream.read_exact(&mut name).await?;
    let port = stream.read_u16().await?;
    Ok(String::from_utf8(name).ok().map(|name| (name, port)))
}

async fn carry<F, S>(mut stream: TcpStream, dial: impl FnOnce(String, u16) -> F)
where
    F: Future<Output = Option<S>>,
    S: AsyncRead + AsyncWrite + Unpin,
{
    let far = match timeout(GREETING, asked(&mut stream)).await {
        Ok(Ok(Some((host, port)))) => dial(host, port).await,
        _ => None,
    };
    let Some(mut far) = far else {
        let _ = stream.write_all(&MISSED).await;
        return;
    };
    if stream.write_all(&REACHED).await.is_ok() {
        let _ = copy_bidirectional(&mut stream, &mut far).await;
    }
}

async fn serve<D, F, S>(listener: TcpListener, dial: D) -> io::Result<()>
where
    D: Fn(String, u16) -> F + Clone + Send + 'static,
    F: Future<Output = Option<S>> + Send + 'static,
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    loop {
        match listener.accept().await {
            Ok((stream, _)) => drop(tokio::spawn(carry(stream, dial.clone()))),
            Err(_) => sleep(Duration::from_millis(50)).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tor;
    use std::io::{Read, Write};

    #[test]
    fn the_included_tor_speaks_like_any_other() {
        let echo = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let target = echo.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = echo.accept().unwrap();
            let mut word = [0; 4];
            stream.read_exact(&mut word).unwrap();
            stream.write_all(&word).unwrap();
        });
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let place = listener.local_addr().unwrap().to_string();
        runtime.spawn(serve(listener, move |host, port| async move {
            if (host.as_str(), port) == ("node.onion", 50001) { TcpStream::connect(target).await.ok() } else { None }
        }));
        let silent = std::net::TcpStream::connect(&place).unwrap();
        assert!(tor::answers(&place));
        assert!(tor::reach(&place, "other.onion", 50001).is_err());
        let mut stream = tor::reach(&place, "node.onion", 50001).unwrap();
        stream.write_all(b"nodo").unwrap();
        let mut word = [0; 4];
        stream.read_exact(&mut word).unwrap();
        assert_eq!(&word, b"nodo");
        drop(silent);
    }
}
