use crate::included;
use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{PoisonError, RwLock};
use std::time::Duration;

pub const USUAL: [&str; 2] = ["127.0.0.1:9050", "127.0.0.1:9150"];
const KNOCK: Duration = Duration::from_secs(4);
pub const PATIENCE: Duration = Duration::from_secs(45);
const VERSION: u8 = 5;
const OPEN: u8 = 0;
const CONNECT: u8 = 1;
const ADDRESS: u8 = 1;
const NAME: u8 = 3;
const LONG_ADDRESS: u8 = 4;

static CHOSEN: RwLock<Option<String>> = RwLock::new(None);

pub fn choose(place: Option<String>) {
    let mut chosen = CHOSEN.write().unwrap_or_else(PoisonError::into_inner);
    if *chosen != place && chosen.as_deref() == Some(included::NAME) {
        included::stop();
    }
    *chosen = place;
}

fn found(chosen: &str) -> Option<String> {
    if chosen == included::NAME { included::place() } else { Some(chosen.to_string()) }
}

pub fn place() -> Option<String> {
    let chosen = CHOSEN.read().unwrap_or_else(PoisonError::into_inner).clone();
    match chosen {
        Some(chosen) => found(&chosen),
        None => find().or_else(included::place),
    }
}

pub fn is_onion(address: &str) -> bool {
    let bare = address.split_once("://").map_or(address, |(_, rest)| rest);
    let place = bare.split('/').next().unwrap_or_default();
    let host = place.rsplit_once('@').map_or(place, |(_, host)| host);
    host.rsplit_once(':').map_or(host, |(name, _)| name).to_ascii_lowercase().ends_with(".onion")
}

fn refused(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::ConnectionRefused, text.to_string())
}

fn greet(place: &str) -> io::Result<TcpStream> {
    let stream = place.to_socket_addrs()?.find_map(|address| TcpStream::connect_timeout(&address, KNOCK).ok());
    let mut stream = stream.ok_or_else(|| refused("the Tor proxy did not answer"))?;
    stream.set_read_timeout(Some(KNOCK))?;
    stream.set_write_timeout(Some(KNOCK))?;
    stream.write_all(&[VERSION, 1, OPEN])?;
    let mut answer = [0; 2];
    stream.read_exact(&mut answer)?;
    (answer == [VERSION, OPEN]).then_some(stream).ok_or_else(|| refused("the Tor proxy refused the connection"))
}

pub fn tidy(typed: &str) -> Option<String> {
    let bare = typed.trim().trim_end_matches('/');
    let bare = ["socks5h://", "socks5://"].iter().find_map(|scheme| bare.strip_prefix(scheme)).unwrap_or(bare);
    let (host, port) = bare.rsplit_once(':')?;
    let clean = !host.is_empty() && !host.chars().any(|letter| letter.is_whitespace() || letter.is_control() || "/@".contains(letter));
    (clean && port.parse::<u16>().is_ok_and(|port| port > 0)).then(|| bare.to_string())
}

pub fn answers(place: &str) -> bool {
    greet(place).is_ok()
}

pub fn find() -> Option<String> {
    USUAL.iter().find(|place| answers(place)).map(|place| place.to_string())
}

pub fn reach(place: &str, host: &str, port: u16) -> io::Result<TcpStream> {
    let place = &found(place).ok_or_else(|| refused("the included Tor did not start"))?;
    let length = u8::try_from(host.len()).ok().filter(|length| *length > 0).ok_or_else(|| refused("the address is not valid"))?;
    let mut stream = greet(place)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    let request = [&[VERSION, CONNECT, 0, NAME, length][..], host.as_bytes(), &port.to_be_bytes()].concat();
    stream.write_all(&request)?;
    let mut head = [0; 4];
    stream.read_exact(&mut head)?;
    if head[..2] != [VERSION, OPEN] {
        return Err(refused("the Tor network could not reach the address"));
    }
    let rest = match head[3] {
        ADDRESS => 4,
        LONG_ADDRESS => 16,
        NAME => {
            let mut size = [0];
            stream.read_exact(&mut size)?;
            usize::from(size[0])
        }
        _ => return Err(refused("the Tor proxy answered something unknown")),
    };
    stream.read_exact(&mut vec![0; rest + 2])?;
    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)?;
    Ok(stream)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc::{channel, Receiver};

    pub fn proxy(places: Vec<(&'static str, String)>) -> (String, Receiver<(String, u16)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let place = listener.local_addr().unwrap().to_string();
        let (send, receive) = channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let (mut stream, send, places) = (stream.unwrap(), send.clone(), places.clone());
                std::thread::spawn(move || {
                    let mut greeting = [0; 3];
                    stream.read_exact(&mut greeting).unwrap();
                    stream.write_all(&[5, 0]).unwrap();
                    let mut head = [0; 5];
                    if stream.read_exact(&mut head).is_err() {
                        return;
                    }
                    let mut rest = vec![0; usize::from(head[4]) + 2];
                    stream.read_exact(&mut rest).unwrap();
                    let port = rest.split_off(rest.len() - 2);
                    let name = String::from_utf8(rest).unwrap();
                    let target = places.into_iter().find(|(known, _)| *known == name).map(|(_, target)| target);
                    let _ = send.send((name, u16::from_be_bytes([port[0], port[1]])));
                    let Some(target) = target else {
                        stream.write_all(&[5, 4, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
                        return;
                    };
                    let mut far = TcpStream::connect(target).unwrap();
                    stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
                    let (mut back, mut near) = (far.try_clone().unwrap(), stream.try_clone().unwrap());
                    std::thread::spawn(move || {
                        let _ = io::copy(&mut back, &mut near);
                        let _ = near.shutdown(std::net::Shutdown::Write);
                    });
                    let _ = io::copy(&mut stream, &mut far);
                });
            }
        });
        (place, receive)
    }

    #[test]
    fn names_are_resolved_by_the_tor_network() {
        let (place, asked) = proxy(Vec::new());
        assert!(answers(&place));
        assert!(reach(&place, "example.onion", 443).is_err());
        assert_eq!(asked.recv().unwrap(), ("example.onion".to_string(), 443));
    }

    #[test]
    fn onion_addresses_and_proxies_are_recognized() {
        for address in ["http://abc.onion", "abc.onion:50001", "http://me:word@ABC.onion:8545/path", "tcp://abc.onion:1"] {
            assert!(is_onion(address), "{address}");
        }
        for address in ["http://127.0.0.1:8545", "http://onion.example", "http://example.com/abc.onion"] {
            assert!(!is_onion(address), "{address}");
        }
        assert_eq!(tidy(" socks5://127.0.0.1:9050/ ").as_deref(), Some("127.0.0.1:9050"));
        for typed in ["", "127.0.0.1", "127.0.0.1:0", "http://127.0.0.1:9050", "a b:1"] {
            assert_eq!(tidy(typed), None, "{typed}");
        }
    }
}
