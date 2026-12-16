//! The jail tests' fixtures: whether this host can run bubblewrap at all, and a temporary directory that holds only test files.
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Whether bubblewrap runs here with every namespace unshared; a host without it skips with a line saying so.
pub fn capable() -> bool {
    let ran = Command::new("bwrap")
        .args([
            "--unshare-all",
            "--die-with-parent",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
        ])
        .args(["--ro-bind-try", "/lib64", "/lib64", "--", "/usr/bin/true"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !ran {
        eprintln!("skipped: bubblewrap cannot unshare namespaces on this host");
    }
    ran
}

/// A mktemp directory with a marker file; it is removed only while the marker is still there.
pub struct Dir(PathBuf);

impl Dir {
    pub fn new() -> Self {
        let made = Command::new("mktemp")
            .arg("-d")
            .arg(std::env::temp_dir().join("flea-jail.XXXXXXXX"))
            .output()
            .unwrap();
        let root = PathBuf::from(String::from_utf8(made.stdout).unwrap().trim());
        assert!(root.is_absolute() && root.starts_with(std::env::temp_dir()));
        std::fs::write(root.join(".flea-test-sandbox"), "S01").unwrap();
        Self(root)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        if self.0.join(".flea-test-sandbox").is_file() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

/// A three-frame 40x40 GIF, so an animation's frames come back one for one.
pub fn animated_gif(path: &std::path::Path) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = image::codecs::gif::GifEncoder::new(file);
    let frames = (0..3u8).map(|shade| {
        let pixels = image::RgbaImage::from_pixel(40, 40, image::Rgba([shade * 80, 40, 200, 255]));
        image::Frame::from_parts(pixels, 0, 0, image::Delay::from_numer_denom_ms(100, 1))
    });
    encoder.encode_frames(frames).unwrap();
}
