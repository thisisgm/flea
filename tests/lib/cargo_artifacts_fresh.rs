//! Freshness verification for reusing a Cargo-built backend binary across GUI test suites.
use flea::jsondoc::{self, Json};
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

const REQUIRED_INPUTS: [&str; 4] = [
    "Cargo.toml",
    "Cargo.lock",
    "build.rs",
    "src/startup-order.txt",
];

pub(super) fn pin_fresh_binary_with_hook(
    workspace: &Path,
    built: &Path,
    name: &str,
    library: &Path,
    destination: &Path,
    env_var: impl Fn(&str) -> Option<String>,
    after_pin: impl FnOnce(),
) -> Option<PathBuf> {
    let profile = built.parent()?;
    let pinned = super::pin_binary_with_meta(built, destination)?;
    after_pin();
    if verify_pinned_binary(workspace, profile, &pinned, name, library, &env_var).is_some() {
        Some(destination.to_path_buf())
    } else {
        let _ = std::fs::remove_file(destination);
        None
    }
}

fn verify_pinned_binary(
    workspace: &Path,
    profile: &Path,
    pinned: &super::PinRecord,
    name: &str,
    library: &Path,
    env_var: &impl Fn(&str) -> Option<String>,
) -> Option<()> {
    let built_at = pinned.modified;
    let unit_bin = unit_binary_by_id(profile, name, (pinned.dev, pinned.ino))?;
    let bin_fp_dir = unit_fingerprint_dir(&unit_bin)?;
    let test_lib_fp_dir = unit_fingerprint_dir(library)?;
    let bin_json = read_json(&bin_fp_dir.join(format!("bin-{name}.json")))?;
    let test_lib_json = read_json(&test_lib_fp_dir.join(format!("lib-{name}.json")))?;
    let crate_name = name.replace('-', "_");
    let bin_lib_fp = dep_fp(&bin_json, &crate_name)?;
    let bin_lib_fp_dir = find_fp_dir(profile, name, &format!("lib-{crate_name}"), bin_lib_fp)?;
    let bin_lib_json = read_json(&bin_lib_fp_dir.join(format!("lib-{crate_name}.json")))?;
    let (bin_lib_rlib, bin_lib_depfile) =
        unit_lib_artifacts(profile, name, &crate_name, &bin_lib_fp_dir)?;
    // Cargo stamps dep-<unit> with the start of compilation so edits during a build trip freshness.
    let bin_dep_at = modified(&bin_fp_dir.join(format!("dep-bin-{name}")))?.min(built_at);
    let lib_dep_at = modified(&bin_lib_fp_dir.join(format!("dep-lib-{crate_name}")))?.min(built_at);
    let required_at = bin_dep_at.min(lib_dep_at);
    if modified(&bin_lib_rlib)? > built_at
        || !unit_metadata_matches(&bin_json, &bin_lib_json, &test_lib_json)
        || !build_script_fresh(
            workspace,
            profile,
            required_at,
            name,
            &bin_json,
            &bin_lib_json,
            &test_lib_json,
            env_var,
        )
        || !required_inputs_fresh(workspace, required_at)
    {
        return None;
    }
    let bin_d = std::fs::read_to_string(unit_bin.with_extension("d")).ok()?;
    let lib_d = std::fs::read_to_string(bin_lib_depfile).ok()?;
    let fresh = depfile_fresh(workspace, bin_dep_at, &bin_d, env_var)
        && depfile_fresh(workspace, lib_dep_at, &lib_d, env_var);
    let workspace_verified = [&bin_d, &lib_d].iter().any(|text| {
        text.lines()
            .any(|l| l.starts_with("# env-dep:CARGO_MANIFEST_DIR="))
    });
    (fresh && workspace_verified).then_some(())
}

// Cargo hard links <profile>/flea to <profile>/deps/flea-1a2b (Cargo 1.99) or <profile>/build/flea/1a2b/out/flea (Cargo 1.100).
fn unit_binary_by_id(profile: &Path, name: &str, wanted: (u64, u64)) -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    let entries = |dir: PathBuf| std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries(profile.join("build").join(name))
        .map(|unit| unit.path().join("out").join(name))
        .chain(entries(profile.join("deps")).map(|entry| entry.path()))
        .find(|path| id(path) == Some(wanted))
}

fn unit_fingerprint_dir(artifact: &Path) -> Option<PathBuf> {
    let parent = artifact.parent()?;
    if parent.file_name().is_some_and(|name| name == "out") {
        return Some(parent.parent()?.join("fingerprint"));
    }
    if parent.file_name().is_some_and(|name| name == "deps") {
        let stem = artifact.file_stem()?.to_str()?;
        let unit = if artifact.extension().is_some_and(|ext| ext == "rlib") {
            stem.strip_prefix("lib")?
        } else {
            stem
        };
        return Some(parent.parent()?.join(".fingerprint").join(unit));
    }
    None
}

fn unit_lib_artifacts(
    profile: &Path,
    package: &str,
    crate_name: &str,
    fp_dir: &Path,
) -> Option<(PathBuf, PathBuf)> {
    let (out_dir, hash) = if fp_dir.file_name().is_some_and(|n| n == "fingerprint") {
        let unit = fp_dir.parent()?;
        (unit.join("out"), unit.file_name()?.to_str()?)
    } else {
        let hash = fp_dir
            .file_name()?
            .to_str()?
            .strip_prefix(&format!("{package}-"))?;
        (profile.join("deps"), hash)
    };
    Some((
        out_dir.join(format!("lib{crate_name}-{hash}.rlib")),
        out_dir.join(format!("{crate_name}-{hash}.d")),
    ))
}

fn unit_metadata_matches(bin: &Json, bin_lib: &Json, test_lib: &Json) -> bool {
    let no_features = |j: &Json| j.get("features").and_then(Json::as_str) == Some("[]");
    if !no_features(bin) || !no_features(bin_lib) || !no_features(test_lib) {
        return false;
    }
    let same_triple = |k: &str| {
        let v = bin.get(k);
        v.is_some() && bin_lib.get(k) == v && test_lib.get(k) == v
    };
    let same_crate = |k: &str| bin_lib.get(k).is_some() && bin_lib.get(k) == test_lib.get(k);
    ["rustc", "profile", "rustflags"]
        .iter()
        .all(|k| same_triple(k))
        && ["path", "target"].iter().all(|k| same_crate(k))
}

#[allow(clippy::too_many_arguments)]
fn build_script_fresh(
    workspace: &Path,
    profile: &Path,
    required_at: SystemTime,
    name: &str,
    bin: &Json,
    bin_lib: &Json,
    test_lib: &Json,
    env_var: &impl Fn(&str) -> Option<String>,
) -> bool {
    let bin_run = dep_fp(bin, "build_script_build");
    if bin_run != dep_fp(bin_lib, "build_script_build")
        || bin_run != dep_fp(test_lib, "build_script_build")
    {
        return false;
    }
    let Some(run_fp) = bin_run else { return true };
    let Some(run_dir) = find_fp_dir(profile, name, "run-build-script-build-script-build", run_fp)
    else {
        return false;
    };
    let Some(run_at) = modified(&run_dir.join("run-build-script-build-script-build")) else {
        return false;
    };
    let Some(run_json) = read_json(&run_dir.join("run-build-script-build-script-build.json"))
    else {
        return false;
    };
    let Some(locals) = run_json.get("local").and_then(Json::as_array) else {
        return false;
    };
    let run_bound = run_at.min(required_at);
    if !locals
        .iter()
        .all(|local| build_local_fresh(workspace, profile, run_bound, local, env_var))
    {
        return false;
    }
    let Some(compile_fp) = dep_fp(&run_json, "build_script_build") else {
        return true;
    };
    let Some(script_dir) =
        find_fp_dir(profile, name, "build-script-build-script-build", compile_fp)
    else {
        return false;
    };
    let Some(script_dep_at) = modified(&script_dir.join("dep-build-script-build-script-build"))
    else {
        return false;
    };
    let script_bound = script_dep_at.min(required_at);
    script_dir
        .parent()
        .and_then(|p| std::fs::read_to_string(p.join("out/build_script_build.d")).ok())
        .is_none_or(|list| depfile_fresh(workspace, script_bound, &list, env_var))
}

fn rerun_output_time(profile: &Path, output: &str) -> Option<SystemTime> {
    let target = profile.parent()?;
    modified(&target.join(output)).or_else(|| {
        target
            .parent()
            .and_then(|root| modified(&root.join(output)))
    })
}

fn build_local_fresh(
    workspace: &Path,
    profile: &Path,
    run_bound: SystemTime,
    local: &Json,
    env_var: &impl Fn(&str) -> Option<String>,
) -> bool {
    if let Some(changed) = local.get("RerunIfChanged") {
        let bound = match changed.get("output").and_then(Json::as_str) {
            Some(output) => match rerun_output_time(profile, output) {
                Some(at) => at.min(run_bound),
                None => return false,
            },
            None => run_bound,
        };
        let ok = changed
            .get("paths")
            .and_then(Json::as_array)
            .is_some_and(|paths| {
                paths.iter().all(|p| {
                    p.as_str()
                        .and_then(|rel| modified(&workspace.join(rel)))
                        .is_some_and(|at| at <= bound)
                })
            });
        if !ok {
            return false;
        }
    }
    if let Some(env_changed) = local.get("RerunIfEnvChanged") {
        let Some(var) = env_changed.get("var").and_then(Json::as_str) else {
            return false;
        };
        let recorded = match env_changed.get("val") {
            Some(Json::Null) => None,
            Some(Json::Str(value)) => Some(value.as_str()),
            _ => return false,
        };
        if env_var(var).as_deref() != recorded {
            return false;
        }
    }
    true
}

fn find_fp_dir(profile: &Path, package: &str, marker: &str, fp: u64) -> Option<PathBuf> {
    // Cargo writes unit fingerprint files as little-endian hex bytes.
    let wanted = format!("{:016x}", fp.swap_bytes());
    let entries = |dir: PathBuf| std::fs::read_dir(dir).into_iter().flatten().flatten();
    let modern = entries(profile.join("build").join(package)).map(|e| e.path().join("fingerprint"));
    let prefix = format!("{package}-");
    let legacy = entries(profile.join(".fingerprint"))
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix))
        });
    modern
        .chain(legacy)
        .find(|dir| std::fs::read_to_string(dir.join(marker)).is_ok_and(|t| t.trim() == wanted))
}

fn read_json(path: &Path) -> Option<Json> {
    jsondoc::parse(&std::fs::read_to_string(path).ok()?).ok()
}

// Sample input: {"deps":[[8834117861150897078,"flea",false,11569665333482674672]]}
fn dep_fp(unit: &Json, crate_name: &str) -> Option<u64> {
    let entry = unit
        .get("deps")?
        .as_array()?
        .iter()
        .filter_map(Json::as_array)
        .find(|entry| entry.get(1).and_then(Json::as_str) == Some(crate_name))?;
    match entry.get(3) {
        Some(Json::Num(value)) => value.parse().ok(),
        _ => None,
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
}

fn required_inputs_fresh(workspace: &Path, bound: SystemTime) -> bool {
    REQUIRED_INPUTS
        .iter()
        .all(|input| modified(&workspace.join(input)).is_some_and(|at| at <= bound))
}

// Sample input, rustc's .d file: "/t/out/flea.d: src/main.rs src/a\ b.rs\n\n# env-dep:CARGO_PKG_VERSION=0.6.1"
pub(super) fn is_fresh(workspace: &Path, built: &Path, list: &str) -> bool {
    let Some(built_at) = modified(built) else {
        return false;
    };
    required_inputs_fresh(workspace, built_at)
        && depfile_fresh(workspace, built_at, list, &|key| std::env::var(key).ok())
}

fn depfile_fresh(
    workspace: &Path,
    built_at: SystemTime,
    list: &str,
    env_var: &impl Fn(&str) -> Option<String>,
) -> bool {
    let Some((_, sources)) = list.lines().next().and_then(|line| line.split_once(": ")) else {
        return false;
    };
    let escaped = sources.replace("\\ ", "\0");
    let listed: Vec<&str> = escaped.split_whitespace().collect();
    if listed.is_empty() {
        return false;
    }
    let sources_fresh = listed.into_iter().all(|source| {
        modified(&workspace.join(source.replace('\0', " "))).is_some_and(|at| at <= built_at)
    });
    sources_fresh
        && list.lines().all(|line| {
            line.strip_prefix("# env-dep:")
                .is_none_or(|entry| env_dep_matches(workspace, entry, env_var))
        })
}

fn env_dep_matches(
    workspace: &Path,
    entry: &str,
    env_var: &impl Fn(&str) -> Option<String>,
) -> bool {
    let (key, recorded) = match entry.split_once('=') {
        Some((key, raw)) => (key, Some(unescape_env(raw))),
        None => (entry, None),
    };
    if key.is_empty() {
        return false;
    }
    match key {
        "CARGO_MANIFEST_DIR" => {
            let (Some(recorded), Ok(expected)) = (recorded, workspace.canonicalize()) else {
                return false;
            };
            Path::new(&recorded)
                .canonicalize()
                .is_ok_and(|path| path == expected)
        }
        "CARGO_PKG_VERSION" => {
            let expected = env_var("CARGO_PKG_VERSION")
                .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
            recorded.as_deref() == Some(expected.as_str())
        }
        _ => env_var(key).as_deref() == recorded.as_deref(),
    }
}

fn unescape_env(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(ch);
        }
    }
    out
}
