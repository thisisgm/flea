//! TLS 1.2 and 1.3 for scoped AirDrop connections.

use std::io;
use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::{
    verify_tls12_signature, verify_tls13_signature, CryptoProvider, WebPkiSupportedAlgorithms,
};
use rustls::pki_types::{pem::PemObject, CertificateDer, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, RootCertStore, ServerConfig, SignatureScheme};

pub use rustls;

pub use crate::identity::Identity;

fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// TLS-1: 1.2 and 1.3 only. rustls has nothing older.
pub const VERSIONS: &[&rustls::SupportedProtocolVersion] =
    &[&rustls::version::TLS13, &rustls::version::TLS12];

/// The receiver's configuration.
pub fn server_config(identity: &Identity) -> io::Result<Arc<ServerConfig>> {
    server(identity, false)
}

pub(crate) fn server(identity: &Identity, contacts: bool) -> io::Result<Arc<ServerConfig>> {
    let provider = provider();
    let builder = ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(VERSIONS)
        .map_err(io::Error::other)?;
    let builder = if contacts {
        use crate::identity::apple;
        let mut roots = RootCertStore::empty();
        let root = CertificateDer::from_pem_slice(apple::ROOT).map_err(io::Error::other)?;
        roots.add(root).map_err(io::Error::other)?;
        let mut hints = RootCertStore::empty();
        for pem in [apple::AAI, apple::AAI2] {
            hints
                .add(CertificateDer::from_pem_slice(pem).map_err(io::Error::other)?)
                .map_err(io::Error::other)?;
        }
        let verifier =
            rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                .add_root_hint_subjects(hints.subjects())
                .allow_unauthenticated()
                .build()
                .map_err(io::Error::other)?;
        builder.with_client_cert_verifier(verifier)
    } else {
        builder.with_no_client_auth()
    };
    let mut config = builder
        .with_single_cert(identity.chain.clone(), identity.key.clone_key())
        .map_err(io::Error::other)?;
    // A Contacts Only request must prove possession of the presented identity.
    config.send_tls13_tickets = 0;
    config.session_storage = Arc::new(rustls::server::NoServerSessionStorage {});
    Ok(Arc::new(config))
}

/// The sender's configuration. `identity` is a client certificate to
/// present; senders don't need one (TLS-3), it's there for tests.
pub fn client_config(identity: Option<&Identity>) -> io::Result<Arc<ClientConfig>> {
    client_config_with_versions(identity, VERSIONS)
}

/// A sender configuration offering only some of [`VERSIONS`], for tests.
#[doc(hidden)]
pub fn client_config_with_versions(
    identity: Option<&Identity>,
    versions: &[&'static rustls::SupportedProtocolVersion],
) -> io::Result<Arc<ClientConfig>> {
    let provider = provider();
    let verifier = Arc::new(AnyServer(provider.signature_verification_algorithms));
    let builder = ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(versions)
        .map_err(io::Error::other)?
        .dangerous()
        .with_custom_certificate_verifier(verifier);
    let config = match identity {
        Some(identity) => builder
            .with_client_auth_cert(identity.chain.clone(), identity.key.clone_key())
            .map_err(io::Error::other)?,
        None => builder.with_no_client_auth(),
    };
    Ok(Arc::new(config))
}

/// The server name a sender sends. AirDrop peers have none, and receivers
/// don't check it.
pub fn server_name() -> ServerName<'static> {
    ServerName::try_from("airdrop.local").unwrap()
}

/// Accepts any server certificate, self-signed included (TLS-2).
#[derive(Debug)]
struct AnyServer(WebPkiSupportedAlgorithms);

impl ServerCertVerifier for AnyServer {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, cert, dss, &self.0)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, cert, dss, &self.0)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.supported_schemes()
    }
}
