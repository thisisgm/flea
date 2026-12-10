//! Mount paths and device identities from the Linux kernel's mountinfo table.
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;

pub struct Mount<'a> {
    pub point: PathBuf,
    pub root: PathBuf,
    pub device: &'a str,
    pub kind: &'a str,
    pub source: &'a str,
}

// Sample input: `23 1 8:13 /@data /mnt/My\040Disk rw shared:7 - ext4 /dev/sda13 rw` yields point "/mnt/My Disk", root "/@data", device "8:13", kind "ext4", source "/dev/sda13".
pub fn entries(body: &str) -> impl Iterator<Item = Mount<'_>> {
    body.lines().filter_map(|line| {
        let (mount, fs) = line.split_once(" - ")?;
        let mut fields = mount.split_ascii_whitespace().skip(2);
        let device = fields.next()?;
        let root = path(fields.next()?);
        let point = path(fields.next()?);
        fields.next()?;
        let mut fs = fs.split_ascii_whitespace();
        let kind = fs.next()?;
        let source = fs.next()?;
        Some(Mount {
            point,
            root,
            device,
            kind,
            source,
        })
    })
}

// Sample input: "/mnt/My\\040Disk" decodes to "/mnt/My Disk"; out-of-range "literal\\400" stays unchanged.
fn path(field: &str) -> PathBuf {
    let mut bytes = field.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    while let Some((&byte, tail)) = bytes.split_first() {
        if byte == b'\\' {
            if let Some((octal, rest)) = tail.split_first_chunk::<3>() {
                if octal.iter().all(|byte| (b'0'..=b'7').contains(byte)) {
                    let value = octal
                        .iter()
                        .fold(0u16, |n, &byte| n * 8 + u16::from(byte - b'0'));
                    if let Ok(value) = u8::try_from(value) {
                        decoded.push(value);
                        bytes = rest;
                        continue;
                    }
                }
            }
        }
        decoded.push(byte);
        bytes = tail;
    }
    PathBuf::from(OsString::from_vec(decoded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mountinfo_reads_device_and_kernel_escaped_paths() {
        let body = "junk\n23 1 8:13 /@data /mnt/My\\040Disk rw shared:7 - ext4 /dev/sda13 rw\n";
        let entries: Vec<_> = entries(body).collect();
        let [mount] = &entries[..] else {
            panic!("one kernel mount")
        };
        assert_eq!(mount.point, PathBuf::from("/mnt/My Disk"));
        assert_eq!(mount.root, PathBuf::from("/@data"));
        assert_eq!(
            (mount.device, mount.kind, mount.source),
            ("8:13", "ext4", "/dev/sda13")
        );
        assert_eq!(path("literal\\400"), PathBuf::from("literal\\400"));
    }
}
