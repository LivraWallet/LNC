use crate::invite::{Invite, ID, KEY};
use curve25519_dalek::montgomery::MontgomeryPoint;
use snow::{Builder, HandshakeState, TransportState};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const PATTERN: &str = "Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s";
const PROLOGUE: &[u8] = b"livra-node-connector/1";
const CHUNK: usize = 48 * 1024;
const TAG: usize = 16;
const MORE: u8 = 0;
const LAST: u8 = 1;
const SECRET: u8 = 2;
const HELLO: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fault;

impl std::fmt::Display for Fault {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("the encrypted channel was refused")
    }
}

impl std::error::Error for Fault {}

impl From<snow::Error> for Fault {
    fn from(_: snow::Error) -> Self {
        Self
    }
}

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Keys {
    pub private: [u8; KEY],
    #[zeroize(skip)]
    pub public: [u8; KEY],
}

fn prologue(id: &[u8; ID]) -> Vec<u8> {
    [PROLOGUE, id].concat()
}

fn builder<'a>() -> Result<Builder<'a>, Fault> {
    Ok(Builder::new(PATTERN.parse()?))
}

impl Keys {
    pub fn create() -> Result<Self, Fault> {
        let mut pair = builder()?.generate_keypair()?;
        let private = pair.private.as_slice().try_into().map_err(|_| Fault);
        let public = pair.public.as_slice().try_into().map_err(|_| Fault);
        pair.private.zeroize();
        Ok(Self { private: private?, public: public? })
    }

    pub fn from_private(private: [u8; KEY]) -> Self {
        Self { private, public: MontgomeryPoint::mul_base_clamped(private).to_bytes() }
    }
}

pub fn secret() -> Result<[u8; KEY], Fault> {
    Ok(Keys::create()?.private)
}

pub struct Opening(Box<HandshakeState>);

impl Opening {
    pub fn start(invite: &Invite, keys: &Keys) -> Result<(Self, Vec<u8>), Fault> {
        let prologue = prologue(&invite.id);
        let mut state = builder()?.prologue(&prologue)?.local_private_key(&keys.private)?.remote_public_key(&invite.key)?.psk(SECRET, &invite.secret)?.build_initiator()?;
        let mut message = vec![0; HELLO];
        let length = state.write_message(&[], &mut message)?;
        message.truncate(length);
        Ok((Self(Box::new(state)), message))
    }

    pub fn finish(mut self, answer: &[u8]) -> Result<Channel, Fault> {
        let mut nothing = [0; HELLO];
        self.0.read_message(answer, &mut nothing)?;
        Channel::new(*self.0)
    }
}

pub struct Reception {
    state: Box<HandshakeState>,
    pub guest: [u8; KEY],
}

impl Reception {
    pub fn start(id: &[u8; ID], keys: &Keys, message: &[u8]) -> Result<Self, Fault> {
        let prologue = prologue(id);
        let mut state = builder()?.prologue(&prologue)?.local_private_key(&keys.private)?.build_responder()?;
        let mut nothing = [0; HELLO];
        state.read_message(message, &mut nothing)?;
        let guest = state.get_remote_static().and_then(|key| key.try_into().ok()).ok_or(Fault)?;
        Ok(Self { state: Box::new(state), guest })
    }

    pub fn accept(mut self, secret: &[u8; KEY]) -> Result<(Channel, Vec<u8>), Fault> {
        self.state.set_psk(usize::from(SECRET), secret)?;
        let mut answer = vec![0; HELLO];
        let length = self.state.write_message(&[], &mut answer)?;
        answer.truncate(length);
        Ok((Channel::new(*self.state)?, answer))
    }
}

pub struct Channel {
    state: TransportState,
    pending: Zeroizing<Vec<u8>>,
}

impl Channel {
    fn new(state: HandshakeState) -> Result<Self, Fault> {
        Ok(Self { state: state.into_transport_mode()?, pending: Zeroizing::default() })
    }

    pub fn seal(&mut self, text: &[u8]) -> Result<Vec<Vec<u8>>, Fault> {
        let count = text.len().div_ceil(CHUNK).max(1);
        (0..count)
            .map(|index| {
                let chunk = &text[index * CHUNK..((index + 1) * CHUNK).min(text.len())];
                let plain = Zeroizing::new([&[if index + 1 == count { LAST } else { MORE }], chunk].concat());
                let mut sealed = vec![0; plain.len() + TAG];
                self.state.write_message(&plain, &mut sealed)?;
                Ok(sealed)
            })
            .collect()
    }

    pub fn open(&mut self, sealed: &[u8], most: usize) -> Result<Option<Zeroizing<Vec<u8>>>, Fault> {
        let mut plain = Zeroizing::new(vec![0; sealed.len()]);
        let length = self.state.read_message(sealed, &mut plain)?;
        let (kind, chunk) = plain[..length].split_first().ok_or(Fault)?;
        if self.pending.len() + chunk.len() > most {
            return Err(Fault);
        }
        self.pending.extend_from_slice(chunk);
        match *kind {
            MORE => Ok(None),
            LAST => Ok(Some(std::mem::take(&mut self.pending))),
            _ => Err(Fault),
        }
    }
}
