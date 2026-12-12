use super::feed::Asset;
use crate::oflags::{O_NOFOLLOW, O_NONBLOCK};
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

const MAX_ASSET: u64 = 512 << 20;
const MAX_REDIRECTS: u32 = 4;
const FEED_TIMEOUT_SECONDS: u32 = 10;
const ASSET_TIMEOUT_SECONDS: u32 = 600;
const MAX_HEADER_BLOCKS: usize = 8;
const MAX_HEADER_BYTES: u64 = 64 * 1024;
const COPY_BUFFER_BYTES: usize = 64 * 1024;
const FETCH_FAILED: &str = "the release download failed";
const INVALID_HTTP: &str = "the release server returned an invalid response";
const MISSING_HTTP: &str = "the release server returned no response headers";

fn curl(url: &str, seconds: u32, limit: u64) -> Command {
    let mut child = Command::new("curl");
    child
        .args([
            "-q",
            "--silent",
            "--fail",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--globoff",
            "--max-time",
            &seconds.to_string(),
            "--max-filesize",
            &limit.to_string(),
            "--location",
            "--proto-redir",
            "=https",
            "--max-redirs",
            &MAX_REDIRECTS.to_string(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .arg("--url")
        .arg(url);
    child
}

fn receive<T>(
    command: &mut Command,
    read: impl FnOnce(&mut BufReader<std::process::ChildStdout>) -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    let mut child = command.spawn().map_err(|_| FETCH_FAILED)?;
    let mut pipe = BufReader::new(child.stdout.take().ok_or(FETCH_FAILED)?);
    let result = read(&mut pipe);
    drop(pipe);
    if result.is_err() && !matches!(result, Err(MISSING_HTTP)) {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| FETCH_FAILED)?;
    match result {
        Ok(value) if status.success() => Ok(value),
        Err(MISSING_HTTP) if status.success() => Err(INVALID_HTTP),
        Ok(_) | Err(MISSING_HTTP) => Err(FETCH_FAILED),
        Err(error) => Err(error),
    }
}

pub(super) fn small(url: &str, limit: u64) -> Result<Vec<u8>, &'static str> {
    receive(&mut curl(url, FEED_TIMEOUT_SECONDS, limit), |pipe| {
        let mut data = Vec::new();
        pipe.take(limit + 1)
            .read_to_end(&mut data)
            .map_err(|_| FETCH_FAILED)?;
        if data.len() as u64 > limit {
            return Err("the release response exceeds its size limit");
        }
        Ok(data)
    })
}

pub(super) fn download(
    asset: &Asset,
    path: &Path,
    progress: impl FnMut(u8) -> Result<(), &'static str>,
) -> Result<(), &'static str> {
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(|_| "could not create the update file")?;
    let digest = receive(
        curl(&asset.url, ASSET_TIMEOUT_SECONDS, MAX_ASSET)
            .args(["--include", "--suppress-connect-headers"]),
        |pipe| {
            let total = content_length(pipe)?;
            copy_and_hash(pipe, &mut output, MAX_ASSET, total, progress)
        },
    )?;
    if digest != asset.sha256 {
        return Err("the downloaded release failed SHA-256 verification");
    }
    output
        .sync_all()
        .map_err(|_| "could not save the update file")
}

pub(super) fn open_regular(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(O_NONBLOCK | O_NOFOLLOW)
        .open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("expected a regular update file"));
    }
    Ok(file)
}

pub(super) fn verify(path: &Path, expected: &str) -> Result<File, &'static str> {
    use std::io::{Seek, SeekFrom};
    let mut file =
        open_regular(path).map_err(|_| "could not open a regular verified update file")?;
    let digest = copy_and_hash(&mut file, &mut io::sink(), MAX_ASSET, None, |_| Ok(()))?;
    if digest != expected {
        return Err("the downloaded release failed SHA-256 verification");
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|_| "could not rewind the update file")?;
    Ok(file)
}

fn copy_and_hash(
    input: &mut impl Read,
    output: &mut impl Write,
    limit: u64,
    total: Option<u64>,
    mut progress: impl FnMut(u8) -> Result<(), &'static str>,
) -> Result<String, &'static str> {
    if total.is_some_and(|size| size == 0 || size > limit) {
        return Err("the release asset is empty or exceeds its size limit");
    }
    let mut hash = Sha256::new();
    let mut bytes = [0; COPY_BUFFER_BYTES];
    let mut count = 0;
    let mut percent = 0;
    loop {
        let read = match input.read(&mut bytes) {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(FETCH_FAILED),
        };
        if read == 0 {
            break;
        }
        count += read as u64;
        if count > total.unwrap_or(limit) {
            return Err("the release asset exceeds its size limit");
        }
        // write_all retries Interrupted and completes short writes.
        output
            .write_all(&bytes[..read])
            .map_err(|_| "could not save the update file")?;
        hash.update(&bytes[..read]);
        if let Some(total) = total {
            let next = (count * 100 / total).min(99) as u8;
            if next > percent {
                progress(next)?;
                percent = next;
            }
        }
    }
    if count == 0 || total.is_some_and(|total| count != total) {
        return Err("the release asset is incomplete");
    }
    Ok(format!("{:x}", hash.finalize()))
}

// Curl follows redirects and prints each response header block before the final body.
// Sample input: "HTTP/2 200\r\nContent-Length: 3\r\n\r\nabc".
fn content_length(pipe: &mut impl BufRead) -> Result<Option<u64>, &'static str> {
    for _ in 0..MAX_HEADER_BLOCKS {
        let mut header = pipe.take(MAX_HEADER_BYTES);
        let mut line = String::new();
        if header.read_line(&mut line).map_err(|_| INVALID_HTTP)? == 0 {
            return Err(MISSING_HTTP);
        }
        let mut words = line.split_ascii_whitespace();
        if !words.next().is_some_and(|word| word.starts_with("HTTP/")) {
            return Err(INVALID_HTTP);
        }
        let status = words
            .next()
            .and_then(|word| word.parse::<u16>().ok())
            .ok_or(INVALID_HTTP)?;
        let mut length = None;
        loop {
            line.clear();
            header.read_line(&mut line).map_err(|_| INVALID_HTTP)?;
            match line.as_str() {
                "\r\n" => break,
                "" => return Err(INVALID_HTTP),
                _ => {}
            }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    if length.is_some() {
                        return Err(INVALID_HTTP);
                    }
                    length = Some(value.trim().parse().map_err(|_| INVALID_HTTP)?);
                }
            }
        }
        match status {
            200 => return Ok(length),
            100..=199 | 300..=399 => {}
            _ => return Err(INVALID_HTTP),
        }
    }
    Err(INVALID_HTTP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn update_digest_verifies_the_same_regular_file_and_refuses_mismatches_and_links() {
        let root = TestDir::new("update-digest");
        let path = root.file("asset", "abc");
        let mut verified = verify(&path, ABC_SHA256).unwrap();
        let mut contents = String::new();
        verified.read_to_string(&mut contents).unwrap();
        assert_eq!(contents, "abc");
        assert!(verify(&path, &"0".repeat(64)).is_err());
        let link = root.join("link");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(verify(&link, ABC_SHA256).is_err());
    }

    #[test]
    fn update_fetch_distinguishes_curl_failure_empty_output_and_size_rejection() {
        let request = |response, status| {
            receive(
                Command::new("sh")
                    .args([
                        "-c",
                        "printf '%s' \"$1\"; exit \"$2\"",
                        "sh",
                        response,
                        status,
                    ])
                    .stdout(Stdio::piped()),
                |pipe| {
                    let total = content_length(pipe)?;
                    copy_and_hash(pipe, &mut io::sink(), 3, total, |_| Ok(()))
                },
            )
        };
        assert_eq!(request("", "7"), Err(FETCH_FAILED));
        assert_eq!(request("", "0"), Err(INVALID_HTTP));
        let complete = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc";
        assert_eq!(request(complete, "7"), Err(FETCH_FAILED));
        assert_eq!(request(complete, "0").as_deref(), Ok(ABC_SHA256));
        assert_eq!(
            request("HTTP/2 200\r\nContent-Length: 4\r\n\r\nabcd", "7"),
            Err("the release asset is empty or exceeds its size limit")
        );
    }

    #[test]
    fn update_copy_retries_interrupted_reads_and_writes() {
        struct InterruptOnce<T>(T, bool);
        impl<T: Read> Read for InterruptOnce<T> {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if std::mem::replace(&mut self.1, false) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                self.0.read(buf)
            }
        }
        impl<T: Write> Write for InterruptOnce<T> {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if std::mem::replace(&mut self.1, false) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                self.0.write(buf)
            }
            fn flush(&mut self) -> io::Result<()> {
                self.0.flush()
            }
        }
        let mut reader = InterruptOnce(&b"abc"[..], true);
        let mut writer = InterruptOnce(Vec::new(), true);
        copy_and_hash(&mut reader, &mut writer, 3, Some(3), |_| Ok(())).unwrap();
        assert_eq!(writer.0, b"abc");
    }

    #[test]
    fn update_asset_progress_and_size_are_bounded_by_the_final_response() {
        let mut http =
            &b"HTTP/2 302\r\ncontent-length: 0\r\n\r\nHTTP/2 200\r\nContent-Length: 3\r\n\r\nabc"[..];
        let total = content_length(&mut http).unwrap();
        let mut progress = Vec::new();
        let mut output = Vec::new();
        assert!(copy_and_hash(&mut http, &mut output, 4, total, |p| {
            progress.push(p);
            Ok(())
        })
        .is_ok());
        assert_eq!(output, b"abc");
        assert_eq!(progress, [99]);
        assert!(copy_and_hash(&mut &b"abc"[..], &mut io::sink(), 2, None, |_| Ok(())).is_err());
        assert!(copy_and_hash(&mut &b"ab"[..], &mut io::sink(), 4, Some(3), |_| Ok(())).is_err());
    }

    #[test]
    fn update_curl_disables_local_configuration_and_unsafe_protocols() {
        let command = curl("https://example.invalid", 10, 262144);
        let args = command.get_args().collect::<Vec<_>>();
        assert_eq!(
            &args[..12],
            &[
                "-q",
                "--silent",
                "--fail",
                "--proto",
                "=https",
                "--tlsv1.2",
                "--globoff",
                "--max-time",
                "10",
                "--max-filesize",
                "262144",
                "--location"
            ]
        );
        assert_eq!(&args[12..14], &["--proto-redir", "=https"]);
    }
}
