//! Apple validation records are checked against the dedicated signing CA.

use std::ffi::OsStr;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustls::pki_types::{pem::PemObject, CertificateDer};
use tokio::process::Command;

use crate::proto::plist::{self, Value};

use super::{is_hash, read_bounded, xml, Record, MAX_RECORD};

pub const ROOT: &[u8] = include_bytes!("../../data/certs/apple_root_ca.pem");
pub const AAI: &[u8] = include_bytes!("../../data/certs/apple-aai-ca.pem");
pub const AAI2: &[u8] = include_bytes!("../../data/certs/apple-aai2-ca.pem");
const ACCOUNT_PREFIX: &str = "com.apple.idms.appleid.prd.";
const SIGNER_PREFIX: &str = "AppleIDValidationRecordSigning";

pub async fn available() -> bool {
    openssl(Path::new("/"), ["version"]).await.is_ok()
}

pub async fn verify(record: &[u8]) -> io::Result<Record> {
    verify_with_anchor(record, AAI2).await
}

pub async fn verify_with_anchor(record: &[u8], anchor: &[u8]) -> io::Result<Record> {
    if record.is_empty() || record.len() as u64 > MAX_RECORD {
        return Err(io::Error::other("Invalid Apple validation record size."));
    }
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    std::fs::write(root.join("anchor.pem"), anchor)?;
    std::fs::write(root.join("record.der"), record)?;
    openssl(
        root,
        [
            "cms",
            "-verify",
            "-binary",
            "-inform",
            "DER",
            "-in",
            "record.der",
            "-CAfile",
            "anchor.pem",
            "-no-CApath",
            "-no-CAstore",
            "-partial_chain",
            "-purpose",
            "any",
            "-signer",
            "signer.pem",
            "-out",
            "verified.plist",
        ],
    )
    .await?;
    let signer_pem = read_bounded(&root.join("signer.pem"), 65536)?;
    let mut signers = CertificateDer::pem_slice_iter(&signer_pem);
    let signer = signers
        .next()
        .transpose()
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("Missing record signer."))?;
    if signers.next().is_some()
        || !common_name(signer.as_ref()).is_some_and(|cn| cn.starts_with(SIGNER_PREFIX))
    {
        return Err(io::Error::other("Invalid Apple record signer."));
    }
    let payload = read_bounded(&root.join("verified.plist"), MAX_RECORD)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs_f64();
    parse_record(&payload, now)
        .ok_or_else(|| io::Error::other("Invalid or expired Apple validation record."))
}

fn openssl_path(path: &OsStr) -> PathBuf {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .chain([PathBuf::from("/usr/bin"), PathBuf::from("/bin")])
        .map(|dir| dir.join("openssl"))
        .find(|file| {
            file.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .unwrap_or_else(|| PathBuf::from("/usr/bin/openssl"))
}

async fn openssl(path: &Path, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> io::Result<()> {
    let mut command = Command::new(openssl_path(&std::env::var_os("PATH").unwrap_or_default()));
    command
        .args(args)
        .current_dir(path)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("OPENSSL_CONF", "/dev/null")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let exit = tokio::time::timeout(Duration::from_secs(4), command.status()).await??;
    if !exit.success() {
        return Err(io::Error::other("Apple signing verification failed."));
    }
    Ok(())
}

fn parse_record(payload: &[u8], now: f64) -> Option<Record> {
    let value = if payload.starts_with(b"bplist00") {
        plist::from_bytes(payload, &plist::Limits::default()).ok()?
    } else {
        xml::decode(payload).ok()?
    };
    let dict = value.as_dict()?;
    let account = dict.get("altDsID")?.as_str()?.to_string();
    let Value::Date(date) = dict.get("ValidAsOf")? else {
        return None;
    };
    let period = match dict.get("SuggestValidDuration")? {
        Value::Integer(seconds) => *seconds as f64,
        Value::Real(seconds) => *seconds,
        _ => return None,
    };
    let issued = *date + 978_307_200.0;
    if !issued.is_finite() || !period.is_finite() || issued > now + 300.0 || issued + period <= now
    {
        return None;
    }
    let hashes = ["ValidatedEmailHashes", "ValidatedPhoneHashes"]
        .into_iter()
        .filter_map(|key| dict.get(key).and_then(Value::as_array))
        .flatten()
        .filter_map(Value::as_str)
        .filter(|hash| is_hash(hash))
        .map(str::to_ascii_lowercase)
        .collect();
    Some(Record { account, hashes })
}

pub fn account(cert: &[u8]) -> Option<&str> {
    common_name(cert)?
        .strip_prefix(ACCOUNT_PREFIX)
        .filter(|id| !id.is_empty())
}

fn common_name(cert: &[u8]) -> Option<&str> {
    let (_, subject) = names(cert)?;
    let (_, _, mut rdns, _) = tlv(subject)?;
    let mut common = None;
    while !rdns.is_empty() {
        let (0x31, _, mut set, following) = tlv(rdns)? else {
            return None;
        };
        rdns = following;
        while !set.is_empty() {
            let (0x30, _, attribute, following) = tlv(set)? else {
                return None;
            };
            set = following;
            let (0x06, _, oid, tail) = tlv(attribute)? else {
                return None;
            };
            if oid == [0x55, 0x04, 0x03] {
                let (tag, _, value, tail) = tlv(tail)?;
                if !matches!(tag, 0x0c | 0x13 | 0x16) || !tail.is_empty() || common.is_some() {
                    return None;
                }
                common = Some(std::str::from_utf8(value).ok()?);
            }
        }
    }
    common
}

pub fn intermediate(chain: &[CertificateDer<'static>]) -> Option<CertificateDer<'static>> {
    let (issuer, subject) = names(chain.last()?.as_ref())?;
    if issuer == subject {
        return None;
    }
    [AAI, AAI2]
        .into_iter()
        .flat_map(CertificateDer::pem_slice_iter)
        .filter_map(Result::ok)
        .find(|cert| names(cert.as_ref()).is_some_and(|(_, candidate)| candidate == issuer))
}

type Tlv<'a> = (u8, &'a [u8], &'a [u8], &'a [u8]);

fn tlv(bytes: &[u8]) -> Option<Tlv<'_>> {
    let (&tag, bytes_after_tag) = bytes.split_first()?;
    let (&first, rest) = bytes_after_tag.split_first()?;
    let (len, body) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let n = usize::from(first & 0x7f);
        if !(1..=4).contains(&n) {
            return None;
        }
        let (encoded, body) = rest.split_at_checked(n)?;
        let len = encoded
            .iter()
            .fold(0usize, |a, &b| (a << 8) | usize::from(b));
        (len, body)
    };
    let (value, tail) = body.split_at_checked(len)?;
    Some((tag, &bytes[..bytes.len() - tail.len()], value, tail))
}

fn names(cert: &[u8]) -> Option<(&[u8], &[u8])> {
    let (0x30, _, cert, _) = tlv(cert)? else {
        return None;
    };
    let (0x30, _, mut tbs, _) = tlv(cert)? else {
        return None;
    };
    if tbs.first() == Some(&0xa0) {
        tbs = tlv(tbs)?.3;
    }
    let (_, _, _, tbs) = tlv(tbs)?;
    let (_, _, _, tbs) = tlv(tbs)?;
    let (0x30, issuer, _, tbs) = tlv(tbs)? else {
        return None;
    };
    let (_, _, _, tbs) = tlv(tbs)?;
    let (0x30, subject, _, _) = tlv(tbs)? else {
        return None;
    };
    Some((issuer, subject))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_openssl_from_an_absolute_path_directory() {
        let root = tempfile::tempdir().unwrap();
        let executable = root.path().join("openssl");
        std::fs::write(&executable, b"").unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
        let path = std::env::join_paths([Path::new("relative"), root.path()]).unwrap();
        assert_eq!(openssl_path(&path), executable);
    }
}
