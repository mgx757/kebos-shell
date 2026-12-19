//! What the tests of the listener and of the phone manager share: a client that
//! behaves like the phone (it pins the certificate and signs what the protocol
//! asks), and a key to sign with.
use super::protocol::{encode, parse, transcript, Body, Message, Parsed};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use rustls::{
    client::danger::{HandshakeSignatureValid, ServerCertVerifier},
    pki_types::{CertificateDer, ServerName, UnixTime},
    ClientConfig, DigitallySignedStruct, SignatureScheme,
};
use sha2::{Digest, Sha256};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use tokio_rustls::{client::TlsStream, TlsConnector};

pub const ID: &str = "00112233445566778899aabbccddeeff";
pub const TOKEN: &str = "AbCdEfGhIjKlMnOp-_12";

pub fn key() -> SigningKey {
    SigningKey::from_slice(&[5; 32]).unwrap()
}

pub fn public(key: &SigningKey) -> Vec<u8> {
    key.verifying_key().to_sec1_point(false).as_bytes().to_vec()
}

pub fn sign(key: &SigningKey, bytes: &[u8]) -> Vec<u8> {
    let signature: Signature = key.sign(bytes);
    signature.to_bytes().to_vec()
}

/// A client that accepts only the certificate whose SHA-256 it was given, as the phone does.
#[derive(Debug)]
struct Pinned([u8; 32]);

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        if Sha256::digest(end_entity.as_ref()).as_slice() == self.0 {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("not the pinned certificate".into()))
        }
    }
    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        Err(rustls::Error::General("TLS 1.2 is not used".into()))
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        let provider = rustls::crypto::ring::default_provider();
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &provider.signature_verification_algorithms,
        )
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub async fn connect(address: SocketAddr, pin: [u8; 32]) -> std::io::Result<TlsStream<TcpStream>> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Pinned(pin)))
        .with_no_client_auth();
    let tcp = TcpStream::connect(address).await?;
    TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("kebos-shell").unwrap(), tcp)
        .await
}

pub async fn send(stream: &mut TlsStream<TcpStream>, message: Message) {
    stream.write_all(&encode(&message).unwrap()).await.unwrap();
}

/// The next message, or `None` when the connection ended.
pub async fn receive(stream: &mut TlsStream<TcpStream>) -> Option<Message> {
    let mut length = [0u8; 4];
    timeout(Duration::from_secs(5), stream.read_exact(&mut length))
        .await
        .ok()?
        .ok()?;
    let mut payload = vec![0u8; u32::from_le_bytes(length) as usize];
    timeout(Duration::from_secs(5), stream.read_exact(&mut payload))
        .await
        .ok()?
        .ok()?;
    match parse(&payload) {
        Parsed::Message(message) => Some(message),
        other => panic!("not a message: {other:?}"),
    }
}

/// Whether the connection ends, after anything still waiting to be read.
pub async fn is_closed(stream: &mut TlsStream<TcpStream>) -> bool {
    let mut buffer = [0u8; 4096];
    loop {
        match timeout(Duration::from_secs(5), stream.read(&mut buffer)).await {
            Ok(Ok(0) | Err(_)) => return true,
            Ok(Ok(_)) => continue,
            Err(_) => return false,
        }
    }
}

pub fn hello() -> Message {
    Message::new(
        1,
        Body::Hello {
            app: "ishell".into(),
            app_version: "1".into(),
            protocol: vec![1],
        },
    )
}

/// Hello, then the challenge, then an answer signed by `signer` over `pin`.
pub async fn log_in(
    stream: &mut TlsStream<TcpStream>,
    pin: [u8; 32],
    signer: &SigningKey,
) -> Vec<Message> {
    log_in_labelled(stream, pin, signer).await.0
}

/// As [`log_in`], and the connection's label too, which signed actions need.
pub async fn log_in_labelled(
    stream: &mut TlsStream<TcpStream>,
    pin: [u8; 32],
    signer: &SigningKey,
) -> (Vec<Message>, Vec<u8>) {
    send(stream, hello()).await;
    assert!(matches!(
        receive(stream).await.unwrap().body,
        Body::Hello { .. }
    ));
    let Body::Challenge { nonce, connection } = receive(stream).await.unwrap().body else {
        panic!("no challenge");
    };
    let bytes = transcript::auth(&pin, &connection, &nonce, ID).unwrap();
    send(
        stream,
        Message::new(
            2,
            Body::Auth {
                device_id: ID.into(),
                signature: sign(signer, &bytes),
            },
        ),
    )
    .await;
    let mut out = vec![];
    while let Some(message) = receive(stream).await {
        let done = matches!(message.body, Body::Snapshot { .. } | Body::Error { .. });
        out.push(message);
        if done {
            break;
        }
    }
    (out, connection)
}
