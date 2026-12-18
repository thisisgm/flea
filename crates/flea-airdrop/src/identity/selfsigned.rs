use std::fs;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use super::{apple, read_bounded};

pub struct Identity {
    pub cert: CertificateDer<'static>,
    pub(crate) chain: Vec<CertificateDer<'static>>,
    pub(crate) key: PrivateKeyDer<'static>,
}

impl Identity {
    pub fn generate() -> io::Result<Self> {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(io::Error::other)?;
        let mut params = rcgen::CertificateParams::new(Vec::new()).map_err(io::Error::other)?;
        params.distinguished_name = rcgen::DistinguishedName::new();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Flea");
        let cert = params
            .self_signed(&key)
            .map_err(io::Error::other)?
            .der()
            .clone();
        let key = PrivatePkcs8KeyDer::from(key.serialize_der());
        Ok(Self {
            cert: cert.clone(),
            chain: vec![cert],
            key: key.into(),
        })
    }

    pub fn load_or_generate(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let lock = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join("tls.lock"))?;
        // SAFETY: the lock descriptor remains valid until this function returns.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let cert_path = dir.join("tls-cert.der");
        let key_path = dir.join("tls-key.der");
        if let (Ok(cert), Ok(key)) = (
            read_bounded(&cert_path, 32768),
            read_bounded(&key_path, 32768),
        ) {
            let cert = CertificateDer::from(cert);
            let key = PrivatePkcs8KeyDer::from(key).into();
            let identity = Self {
                cert: cert.clone(),
                chain: vec![cert],
                key,
            };
            if crate::net::tls::server_config(&identity).is_ok() {
                return Ok(identity);
            }
        }
        let identity = Self::generate()?;
        write_private(dir, &key_path, identity.key.secret_der())?;
        write_private(dir, &cert_path, identity.cert.as_ref())?;
        Ok(identity)
    }

    pub fn from_pem(cert: &[u8], key: &[u8]) -> io::Result<Self> {
        let mut chain = CertificateDer::pem_slice_iter(cert)
            .collect::<Result<Vec<_>, _>>()
            .map_err(io::Error::other)?;
        let cert = chain
            .first()
            .cloned()
            .ok_or_else(|| io::Error::other("The identity has no certificate."))?;
        if let Some(intermediate) = apple::intermediate(&chain) {
            chain.push(intermediate);
        }
        let key = PrivateKeyDer::from_pem_slice(key).map_err(io::Error::other)?;
        let identity = Self { cert, chain, key };
        crate::net::tls::server_config(&identity)?;
        Ok(identity)
    }
}

fn write_private(dir: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut temporary = tempfile::NamedTempFile::new_in(dir)?;
    temporary.write_all(bytes)?;
    temporary.as_file().sync_all()?;
    temporary.persist(path)?;
    Ok(())
}
