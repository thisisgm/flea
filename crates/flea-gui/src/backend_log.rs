//! One renderer-selection sentence, using GPUI's actual adapter and any rejected Vulkan attempt,
//! each refused adapter for a failed start, and fatal Linux platform event-loop errors.
use log::{Level, LevelFilter, Log, Metadata, Record, SetLoggerError};
use std::cell::RefCell;

const RENDERER: &str = "gpui_renderer_wgpu::wgpu_renderer";
const CONTEXT: &str = "gpui_renderer_wgpu::wgpu_context";
const PLATFORM: &str = "gpui_platform_linux::linux::platform";
const PLATFORM_CRATE: &str = "gpui_platform_linux";
const PLATFORM_FILE_SUFFIX: &str = "/src/linux/platform.rs";
static LOGGER: BackendLog = BackendLog;

thread_local! {
    // GPUI tries both backends synchronously on the window-opening thread.
    static VULKAN_REJECTION: RefCell<Option<String>> = const { RefCell::new(None) };
    static REFUSALS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

// The adapters GPUI tested and refused since the last selection, for the report when no window opens.
pub fn take_refusals() -> Vec<String> {
    REFUSALS.with(|held| held.take())
}

pub fn install() -> Result<(), SetLoggerError> {
    log::set_logger(&LOGGER)?;
    log::set_max_level(LevelFilter::Info);
    Ok(())
}

struct BackendLog;

impl Log for BackendLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        matches!(
            (metadata.target(), metadata.level()),
            (RENDERER, Level::Warn)
                | (CONTEXT, Level::Info)
                | (PLATFORM, Level::Error)
                | ("", Level::Error)
        )
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        if is_platform_error(record) {
            let message = record.args().to_string();
            if let Some(line) = format_platform_error(&message) {
                eprintln!("{line}");
            }
            return;
        }
        if record.target() == PLATFORM || record.target().is_empty() {
            return;
        }
        let message = record.args().to_string();
        if record.target() == RENDERER {
            // Sample input: "No usable Backends(VULKAN) adapter for this window: Failed to create surface: ..."
            // or "No usable hardware Backends(VULKAN) adapter for this window: ...".
            if let Some(reason) = vulkan_rejection(&message) {
                VULKAN_REJECTION.with(|held| *held.borrow_mut() = Some(one_line(reason)));
            }
            return;
        }
        if record.target() != CONTEXT {
            return;
        }
        if let Some(refusal) = refused(&message) {
            REFUSALS.with(|held| held.borrow_mut().push(refusal));
            return;
        }
        if let Some((adapter, backend)) = selected(&message) {
            REFUSALS.with(|held| held.borrow_mut().clear());
            let rejection = VULKAN_REJECTION.with(|held| held.borrow_mut().take());
            if let Some(reason) = rejection.filter(|_| backend == "Gl") {
                eprintln!("flea: Vulkan is unusable, {reason}, so the window starts on OpenGL ({adapter})");
            } else {
                let backend = if backend == "Gl" { "OpenGL" } else { backend };
                eprintln!("flea: the window starts on {backend} ({adapter})");
            }
        }
    }

    fn flush(&self) {}
}

// gpui_util::ResultExt::log_err derives target by splitting file!() on "crates/" and "/src/",
// so vendored layouts without "crates/" emit an empty target while preserving Record::file().
fn is_platform_error(record: &Record<'_>) -> bool {
    record.level() == Level::Error
        && (record.target() == PLATFORM
            || (record.target().is_empty() && record.file().is_some_and(is_platform_file)))
}

fn is_platform_file(file: &str) -> bool {
    let Some(prefix) = file.strip_suffix(PLATFORM_FILE_SUFFIX) else {
        return false;
    };
    let crate_dir = prefix.rsplit_once('/').map_or(prefix, |(_, dir)| dir);
    crate_dir == PLATFORM_CRATE
        || crate_dir
            .strip_prefix("gpui_platform_linux-")
            .is_some_and(|version| !version.is_empty())
}

fn format_platform_error(message: &str) -> Option<String> {
    let line = one_line(message);
    (!line.is_empty()).then(|| format!("flea: {line}"))
}

fn vulkan_rejection(message: &str) -> Option<&str> {
    message
        .strip_prefix("No usable Backends(VULKAN) adapter for this window: ")
        .or_else(|| {
            message.strip_prefix("No usable hardware Backends(VULKAN) adapter for this window: ")
        })
}

// Sample input:
// - "Selected GPU adapter: \"AMD Radeon RX 7900 XTX\" (Vulkan)"
// - "Selected prewarmed GPU (configured=true): Mesa Intel(R) UHD Graphics 630 (Vulkan)"
fn selected(message: &str) -> Option<(String, &str)> {
    let selected = message.strip_prefix("Selected GPU adapter: ").or_else(|| {
        message
            .strip_prefix("Selected prewarmed GPU (")
            .and_then(|rest| rest.split_once("): "))
            .map(|(_, rest)| rest)
    })?;
    let (adapter, backend) = selected.rsplit_once(" (")?;
    Some((one_line(adapter), backend.strip_suffix(')')?))
}

// Sample input: "  Adapter llvmpipe (Gl) failed: Failed to create wgpu device: Limit 'max_storage_buffer_binding_size' value 134217728 is better than allowed 0, trying next...".
fn refused(message: &str) -> Option<String> {
    let tested = message.trim_start().strip_prefix("Adapter ")?;
    let (adapter, reason) = tested
        .strip_suffix(", trying next...")?
        .split_once(" failed: ")?;
    Some(format!(
        "{} was refused: {}",
        one_line(adapter),
        one_line(reason)
    ))
}

fn one_line(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_error_target_filter_and_single_line_formatting() {
        let meta = |target, level| Metadata::builder().target(target).level(level).build();
        assert!(LOGGER.enabled(&meta(PLATFORM, Level::Error)));
        assert!(LOGGER.enabled(&meta("", Level::Error)));
        for ignored in [Level::Warn, Level::Info, Level::Debug, Level::Trace] {
            assert!(!LOGGER.enabled(&meta(PLATFORM, ignored)), "{ignored:?}");
            assert!(!LOGGER.enabled(&meta("", ignored)), "empty/{ignored:?}");
        }
        assert!(LOGGER.enabled(&meta(RENDERER, Level::Warn)));
        assert!(!LOGGER.enabled(&meta(RENDERER, Level::Error)));
        assert!(LOGGER.enabled(&meta(CONTEXT, Level::Info)));
        assert!(!LOGGER.enabled(&meta(CONTEXT, Level::Error)));
        assert!(is_platform_file(
            "source-git-0/gpui_platform_linux-0.3.0/src/linux/platform.rs"
        ));
        assert!(is_platform_file(
            "vendor/gpui_platform_linux/src/linux/platform.rs"
        ));
        assert!(is_platform_file(
            "gpui_platform_linux/src/linux/platform.rs"
        ));
        for rejected in [
            "source-git-0/other_crate-0.1.0/src/linux/platform.rs",
            "source-git-0/gpui_platform_linux_extra-0.3.0/src/linux/platform.rs",
            "source-git-0/gpui_platform_linux_extra/src/linux/platform.rs",
            "source-git-0/gpui_platform_linux-/src/linux/platform.rs",
            "source-git-0/gpui_platform_linux-0.3.0/src/linux/other.rs",
            "foo/src/linux/platform.rs",
            "/src/linux/platform.rs",
            "",
        ] {
            assert!(!is_platform_file(rejected), "{rejected}");
        }
        let rec = |target, level, file| {
            Record::builder()
                .target(target)
                .level(level)
                .file(file)
                .build()
        };
        assert!(is_platform_error(&rec(PLATFORM, Level::Error, None)));
        assert!(is_platform_error(&rec(
            "",
            Level::Error,
            Some("source-git-0/gpui_platform_linux-0.3.0/src/linux/platform.rs")
        )));
        assert!(!is_platform_error(&rec(
            "",
            Level::Warn,
            Some("source-git-0/gpui_platform_linux-0.3.0/src/linux/platform.rs")
        )));
        assert!(!is_platform_error(&rec("", Level::Error, None)));
        assert!(!is_platform_error(&rec(
            "",
            Level::Error,
            Some("source-git-0/other_crate-0.1.0/src/linux/platform.rs")
        )));
        assert_eq!(
            format_platform_error("Event loop error:\n  Protocol error 0\ton wl_surface@12\n"),
            Some("flea: Event loop error: Protocol error 0 on wl_surface@12".to_owned())
        );
        assert_eq!(format_platform_error(" \n\t "), None);
        assert_eq!(
            selected("Selected GPU adapter: \"Test GPU\" (Vulkan)"),
            Some(("\"Test GPU\"".to_owned(), "Vulkan"))
        );
        assert_eq!(
            refused("  Adapter \"Test GPU\" (Gl) failed: Limit\n  mismatch, trying next..."),
            Some("\"Test GPU\" (Gl) was refused: Limit mismatch".to_owned())
        );
    }
}
