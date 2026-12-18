//! The PC's certificate. It is made once and kept, because the phone pins its
//! SHA-256 and a new one unpairs every phone (threat model 3c). Nothing checks
//! it against a chain: the pin is the whole check.
use rustls::{
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
    ServerConfig,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Clone)]
pub struct Identity {
    cert_der: Vec<u8>,
    key_der: Vec<u8>,
    sha256: [u8; 32],
}

// The key is a secret: not even `{:?}` shows it.
impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Identity").finish_non_exhaustive()
    }
}

impl Identity {
    /// A new self-signed ECDSA P-256 certificate.
    pub fn generate() -> Option<Self> {
        let made = rcgen::generate_simple_self_signed(vec!["kebos-shell".to_owned()]).ok()?;
        Some(Self::from_der(
            made.cert.der().to_vec(),
            made.signing_key.serialize_der(),
        ))
    }

    /// An identity that was kept: the certificate and its PKCS #8 key, as DER.
    /// Whether they work together shows in [`Identity::server_config`].
    pub fn from_der(cert_der: Vec<u8>, key_der: Vec<u8>) -> Self {
        let sha256 = Sha256::digest(&cert_der).into();
        Self {
            cert_der,
            key_der,
            sha256,
        }
    }

    /// What the phone pins.
    pub fn sha256(&self) -> [u8; 32] {
        self.sha256
    }

    pub fn cert_der(&self) -> &[u8] {
        &self.cert_der
    }

    /// The private key. Store it protected, and never log or send it.
    pub fn key_der(&self) -> &[u8] {
        &self.key_der
    }

    /// TLS 1.3 only, no client certificate: the phone proves itself in the
    /// protocol, not in TLS.
    pub fn server_config(&self) -> Option<Arc<ServerConfig>> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ServerConfig::builder_with_provider(provider)
            .with_protocol_versions(&[&rustls::version::TLS13])
            .ok()?
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(self.cert_der.clone())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key_der.clone())),
            )
            .ok()?;
        Some(Arc::new(config))
    }
}
