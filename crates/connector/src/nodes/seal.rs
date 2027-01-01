use super::{Outcome, Trouble};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};
use sha2::{Digest, Sha256};
use std::net::TcpStream;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

pub const SCHEME: &str = "ssl://";
pub type Print = [u8; 32];

static KNOWN: LazyLock<Arc<RootCertStore>> = LazyLock::new(|| {
    let mut roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    Arc::new(roots)
});

#[derive(Debug)]
struct Guard {
    usual: Arc<WebPkiServerVerifier>,
    provider: Arc<CryptoProvider>,
    pinned: Option<Print>,
    refused: Mutex<Option<Print>>,
}

impl ServerCertVerifier for Guard {
    fn verify_server_cert(&self, entity: &CertificateDer<'_>, between: &[CertificateDer<'_>], name: &ServerName<'_>, ocsp: &[u8], now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let print: Print = Sha256::digest(entity).into();
        let checked = match self.pinned {
            Some(pinned) if pinned == print => Ok(ServerCertVerified::assertion()),
            Some(_) => Err(CertificateError::ApplicationVerificationFailure.into()),
            None => self.usual.verify_server_cert(entity, between, name, ocsp, now),
        };
        if checked.is_err() {
            *self.refused.lock().unwrap_or_else(PoisonError::into_inner) = Some(print);
        }
        checked
    }

    fn verify_tls12_signature(&self, message: &[u8], entity: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, entity, signed, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], entity: &CertificateDer<'_>, signed: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, entity, signed, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

pub fn parted(address: &str) -> Option<(&str, Option<Print>)> {
    let bare = address.strip_prefix(SCHEME)?;
    match bare.split_once('#') {
        Some((place, print)) => Some((place, Some(hex::decode(print).ok()?.try_into().ok()?))),
        None => Some((bare, None)),
    }
}

pub fn wrap(mut stream: TcpStream, place: &str, pinned: Option<Print>) -> Outcome<StreamOwned<ClientConnection, TcpStream>> {
    let host = place.rsplit_once(':').map_or(place, |(host, _)| host).trim_matches(['[', ']']);
    let name = ServerName::try_from(host.to_string()).map_err(|_| Trouble::Invalid)?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let usual = WebPkiServerVerifier::builder_with_provider(KNOWN.clone(), provider.clone()).build().map_err(|_| Trouble::Unreachable)?;
    let guard = Arc::new(Guard { usual, provider: provider.clone(), pinned, refused: Mutex::new(None) });
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| Trouble::Unreachable)?
        .dangerous()
        .with_custom_certificate_verifier(guard.clone())
        .with_no_client_auth();
    let mut connection = ClientConnection::new(Arc::new(config), name).map_err(|_| Trouble::Unreachable)?;
    while connection.is_handshaking() {
        if connection.complete_io(&mut stream).is_err() {
            let refused = *guard.refused.lock().unwrap_or_else(PoisonError::into_inner);
            return Err(refused.map_or(Trouble::Unreachable, Trouble::Unproven));
        }
    }
    Ok(StreamOwned::new(connection, stream))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::PrivateKeyDer;
    use rustls::{ServerConfig, ServerConnection};
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn server() -> (String, Print) {
        let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".into()]).unwrap();
        let entity = made.cert.der().clone();
        let print = Sha256::digest(&entity).into();
        let key = PrivateKeyDer::Pkcs8(made.signing_key.serialize_der().into());
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_no_client_auth().with_single_cert(vec![entity], key).unwrap();
        let (config, listener) = (Arc::new(config), TcpListener::bind("127.0.0.1:0").unwrap());
        let place = listener.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = StreamOwned::new(ServerConnection::new(config.clone()).unwrap(), stream.unwrap());
                let mut word = [0; 4];
                if stream.read_exact(&mut word).is_ok() {
                    stream.write_all(&word).unwrap();
                }
            }
        });
        (place, print)
    }

    #[test]
    fn an_unknown_certificate_needs_the_owner_and_then_only_it_is_accepted() {
        let (place, print) = server();
        let dial = |pinned| wrap(TcpStream::connect(&place).unwrap(), &place, pinned);
        assert_eq!(dial(None).err(), Some(Trouble::Unproven(print)));
        assert_eq!(dial(Some([7; 32])).err(), Some(Trouble::Unproven(print)));
        let mut line = dial(Some(print)).unwrap();
        line.write_all(b"ping").unwrap();
        let mut word = [0; 4];
        line.read_exact(&mut word).unwrap();
        assert_eq!(&word, b"ping");
    }

    #[test]
    fn the_accepted_certificate_stays_in_the_address() {
        let address = format!("ssl://node.lan:50002#{}", hex::encode([9; 32]));
        assert_eq!(parted(&address), Some(("node.lan:50002", Some([9; 32]))));
        assert_eq!(parted("ssl://node.lan:50002"), Some(("node.lan:50002", None)));
        assert_eq!(parted("ssl://node.lan:50002#00"), None);
        assert_eq!(parted("node.lan:50001"), None);
    }
}
