use super::tests::{listing, octal, png};
use super::*;
use crate::backend::testdir::TestDir;
use crate::backend::thumbcache::{Cache, Hit};
use crate::backend::thumbspec::{AppImagePrograms, Thumbnailers};
use std::cell::Cell;
use std::process::Stdio;
use std::sync::Arc;

const PROFILE: &str = "/run/current-system/sw/bin";

fn profile_only(
    inner: Vec<String>,
    image: &Path,
    work: &mut Work,
    _: Duration,
) -> Result<(), Stop> {
    let mut full = sandbox::wrap(&inner, image, &work.dir);
    sandbox::add_status(&mut full, inner.len());
    let host_programs = [
        ("sh", Path::new("/usr/bin/sh")),
        ("cat", Path::new("/usr/bin/cat")),
        ("mkdir", Path::new("/usr/bin/mkdir")),
    ];
    let mut mounts = sandbox::programs::profile_only_mounts(&host_programs);
    let seven_zip = image.with_file_name("7zz");
    let seven_zip = seven_zip.exact_text();
    mounts.extend([
        "--ro-bind".into(),
        seven_zip.to_string(),
        seven_zip.into_owned(),
    ]);
    let at = full.len() - inner.len();
    full.splice(at..at, mounts);
    let output = super::super::jail::spawn_jailed(&full, |cmd| {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
    })
    .unwrap()
    .child
    .wait_with_output()
    .unwrap();
    assert!(output.status.success(), "{output:?}");
    Ok(())
}

#[test]
fn two_uncached_appimages_share_7zz_and_list_with_the_profile_shell() {
    if super::super::sandboxprobe::skipped() {
        return;
    }
    let root = TestDir::new("appicon-profile");
    let icon = octal(&png(&root));
    let tool = format!(
        "#!{PROFILE}/sh\nfor arg do last=$arg; case $arg in -o*) out=${{arg#-o}};; esac; done\n\
         case $1 in\n\
           l) exec {PROFILE}/cat \"$last\";;\n\
           e) {PROFILE}/mkdir \"$out\" && printf '{icon}' > \"$out/.DirIcon\";;\n\
         esac\n"
    );
    let seven_zip = root.script("7zz", &tool);
    let shell = root.script("sh", "#!/bin/sh\nexit 0\n");
    let discoveries = Cell::new(0);
    let programs = AppImagePrograms::discover(root.path().as_os_str(), |candidate| {
        if candidate == seven_zip {
            discoveries.set(discoveries.get() + 1);
            Some(candidate)
        } else if candidate == shell {
            Some(PathBuf::from(format!("{PROFILE}/sh")))
        } else {
            None
        }
    })
    .unwrap();
    let aliases = Arc::new(Aliases::from_str(""));
    let specs =
        Thumbnailers::from_entries(&[], &aliases).with_appimage_route(&aliases, Some(programs));
    let tables = Tables {
        aliases,
        specs: Arc::new(specs),
        cache: Cache::at(root.join("cache")),
        worker: None,
    };
    for name in ["first.AppImage", "second.AppImage"] {
        let path = root.file(name, &listing(&[(".DirIcon", "")]));
        let job = Job {
            replies: None,
            path,
            mtime: 1,
            trash_identity: None,
            mime: MIMES[0].into(),
            trace: None,
        };
        assert!(matches!(
            tables
                .cache
                .lookup(&job.path, job.mtime, tables.specs.fingerprint()),
            Hit::Miss
        ));
        assert!(matches!(
            run_from_table(&tables, &job, profile_only),
            Outcome::Ready(_)
        ));
    }
    assert_eq!(discoveries.get(), 1);
}

#[test]
fn a_row_has_a_route_only_when_7z_is_there() {
    let aliases = Aliases::load();
    let without = Thumbnailers::from_entries(&[], &aliases).with_appimage_route(&aliases, None);
    assert!(
        without.for_mime(MIMES[0], &aliases).is_none(),
        "the row would be asked for an icon it cannot get"
    );
    let with = Thumbnailers::from_entries(&[], &aliases)
        .with_appimage_route(&aliases, Some(AppImagePrograms::fixture()));
    for mime in MIMES {
        assert!(
            with.for_mime(mime, &aliases).is_some_and(is_route),
            "{} has no route",
            mime
        );
    }
}

#[test]
fn a_thumbnailer_file_that_declares_an_appimage_keeps_it() {
    let aliases = Aliases::load();
    let entries = [(
        "x.thumbnailer".to_string(),
        "[Thumbnailer Entry]\nExec=/usr/bin/true %i\nMimeType=application/vnd.appimage;\n"
            .to_string(),
    )];
    let specs = Thumbnailers::from_entries(&entries, &aliases)
        .with_appimage_route(&aliases, Some(AppImagePrograms::fixture()));
    assert!(!is_route(specs.for_mime(MIMES[0], &aliases).unwrap()));
}
