use livra_link::channel::secret;
use livra_link::{Channel, Fault, Invite, Keys, Opening, Reception};

fn invite(host: &Keys) -> Invite {
    Invite { id: [7; 16], key: host.public, secret: secret().unwrap() }
}

fn connect(host: &Keys, guest: &Keys, invite: &Invite, known: &[u8; 32]) -> Result<(Channel, Channel), Fault> {
    let (opening, hello) = Opening::start(invite, guest)?;
    let reception = Reception::start(&invite.id, host, &hello)?;
    assert_eq!(reception.guest, guest.public);
    let (theirs, answer) = reception.accept(known)?;
    Ok((opening.finish(&answer)?, theirs))
}

#[test]
fn both_sides_talk_after_sharing_the_code() {
    let (host, guest) = (Keys::create().unwrap(), Keys::create().unwrap());
    let invite = invite(&host);
    let (mut app, mut node) = connect(&host, &guest, &invite, &invite.secret).unwrap();
    for size in [0, 1, 48 * 1024, 200_000] {
        let text = vec![9u8; size];
        let sealed = app.seal(&text).unwrap();
        assert!(sealed.iter().all(|piece| piece.len() < 64 * 1024));
        let mut whole = None;
        for piece in &sealed {
            assert!(whole.is_none());
            whole = node.open(piece, 300_000).unwrap();
        }
        assert_eq!(whole.unwrap().as_slice(), text);
    }
    let answer = node.seal(b"done").unwrap();
    assert_eq!(app.open(&answer[0], 100).unwrap().unwrap().as_slice(), b"done");
}

#[test]
fn a_guest_without_the_secret_is_refused() {
    let (host, guest) = (Keys::create().unwrap(), Keys::create().unwrap());
    let invite = invite(&host);
    assert!(connect(&host, &guest, &invite, &[1; 32]).is_err());
}

#[test]
fn another_host_cannot_take_the_place() {
    let (host, other, guest) = (Keys::create().unwrap(), Keys::create().unwrap(), Keys::create().unwrap());
    let invite = invite(&host);
    let (_, hello) = Opening::start(&invite, &guest).unwrap();
    assert!(Reception::start(&invite.id, &other, &hello).is_err());
    assert!(Reception::start(&[8; 16], &host, &hello).is_err());
}

#[test]
fn altered_repeated_or_oversized_messages_are_refused() {
    let (host, guest) = (Keys::create().unwrap(), Keys::create().unwrap());
    let invite = invite(&host);
    let (mut app, mut node) = connect(&host, &guest, &invite, &invite.secret).unwrap();
    let sealed = app.seal(b"balance").unwrap().remove(0);
    let mut changed = sealed.clone();
    changed[3] ^= 1;
    assert!(node.open(&changed, 100).is_err());
    assert!(node.open(&sealed, 100).is_ok());
    assert!(node.open(&sealed, 100).is_err());
    let large = app.seal(&[1; 500]).unwrap().remove(0);
    assert!(node.open(&large, 100).is_err());
}

#[test]
fn keys_are_restored_from_the_private_half() {
    let keys = Keys::create().unwrap();
    assert_eq!(Keys::from_private(keys.private).public, keys.public);
}
