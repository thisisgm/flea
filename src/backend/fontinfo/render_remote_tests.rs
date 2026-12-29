use super::*;
use crate::backend::fontinfo::sample::tests::font_with;
use std::os::unix::fs::PermissionsExt;

fn fake_remote_mount(dir: &Path) -> iomount::BodyGuard {
    iomount::test_hold_body(format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:2 / {} rw - fuse.sshfs sshfs rw\n",
        dir.display()
    ))
}

#[test]
fn remote_font_is_staged_once_and_cached_latin_hit_never_copies() {
    let d = TestDir::new("font-remote-stage");
    let remote = d.dir("remote");
    let root = d.join("cache");
    let path = remote.join("Inter.ttf");
    std::fs::write(&path, std::fs::read(font(&d, "seed.ttf")).unwrap()).unwrap();
    let _mount = fake_remote_mount(&remote);
    iomount::test_reset();

    let rig = Rig::new();
    let mut staged_seen = None;
    let first = answer(
        &ask(&path),
        &rig.mime,
        &rig.aliases,
        &root,
        "magick",
        turn(),
        &mut |args, input, work, _| {
            staged_seen = Some((
                input.to_path_buf(),
                input.starts_with(&work.dir),
                std::fs::metadata(input).unwrap().permissions().mode() & 0o777,
                std::fs::read(input).unwrap() == std::fs::read(&path).unwrap(),
                args.iter().any(|a| a == &input.exact_text()),
            ));
            for i in 0..SAMPLES {
                std::fs::write(work.dir.join(format!("{}.png", i)), PNG).unwrap();
            }
            rig.jobs.set(rig.jobs.get() + 1);
            Ok(())
        },
    );
    let (staged_path, in_work, mode, same_bytes, in_argv) =
        staged_seen.expect("miss must invoke renderer");
    assert_ne!(
        staged_path, path,
        "a remote font must be staged locally, not handed directly to magick"
    );
    assert!(in_work, "staged copy must live inside the work folder");
    assert_eq!(mode, 0o600, "staged copy must be mode 0600");
    assert!(same_bytes, "staged copy must match original font bytes");
    assert!(in_argv, "magick argv must point at the staged copy");
    assert_eq!(
        iomount::test_calls(),
        3,
        "miss resolves, stages once, and rechecks the selection before publishing"
    );
    assert_eq!(files_of(&first).len(), SAMPLES, "{first}");
    assert!(
        !staged_path.exists(),
        "work folder and staged copy must be removed after render"
    );

    // Making root read-only proves a cached Latin hit never creates Work or copies the font.
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o500)).unwrap();
    let second = rig.run(&ask(&path), &root);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(second, first, "cached Latin hit must match first reply");
    assert_eq!(rig.jobs.get(), 1, "cached hit must not re-run magick");

    // Broken remote font error messages must still name the original path, not staged.<ext>.
    let broken = remote.join("broken.ttf");
    std::fs::write(&broken, b"not a real font").unwrap();
    let err_line = answer(
        &ask(&broken),
        &rig.mime,
        &rig.aliases,
        &root,
        "magick",
        turn(),
        &mut |_, input, _, _| {
            Err(op_err(
                "font",
                "magick",
                &format!("unable to read font `{}'", input.exact_text()),
            ))
        },
    );
    assert!(
        err_line.contains(&*broken.exact_text()),
        "error must restore original path: {err_line}"
    );
    assert!(
        !err_line.contains("staged."),
        "error must not leak staged path: {err_line}"
    );

    // A remote font over COPY_LIMIT keeps the direct path without staging.
    let huge = remote.join("huge.ttf");
    let huge_file = std::fs::File::create(&huge).unwrap();
    huge_file.set_len(COPY_LIMIT + 1).unwrap();
    drop(huge_file);
    let mut huge_input = None;
    let mut had_staged = false;
    let _ = answer(
        &ask(&huge),
        &rig.mime,
        &rig.aliases,
        &root,
        "magick",
        turn(),
        &mut |_, input, work, _| {
            huge_input = Some(input.to_path_buf());
            had_staged = work.dir.join("staged.ttf").exists();
            for i in 0..SAMPLES {
                std::fs::write(work.dir.join(format!("{}.png", i)), PNG).unwrap();
            }
            Ok(())
        },
    );
    assert_eq!(
        huge_input.as_deref(),
        Some(huge.as_path()),
        "files over COPY_LIMIT must not be staged"
    );
    assert!(
        !had_staged,
        "files over COPY_LIMIT must leave no staged copy"
    );

    // A FIFO on a remote mount is refused without blocking.
    let fifo = remote.join("pipe.ttf");
    crate::backend::fifotest::mkfifo(&fifo);
    let fifo_line = rig.run(&ask(&fifo), &root);
    assert_eq!(
        field_str(&fifo_line, "err").as_deref(),
        Some("that is not a regular file")
    );
}

#[test]
fn a_cached_look_of_a_remote_font_with_no_latin_letters_never_copies_it_again() {
    let d = TestDir::new("font-remote-cyrillic");
    let remote = d.dir("remote");
    let root = d.join("cache");
    let path = remote.join("Cyrillic.ttf");
    std::fs::write(&path, font_with(&[(0x20, 0x40), (0x0400, 0x04FF)])).unwrap();
    let _mount = fake_remote_mount(&remote);
    let rig = Rig::new();
    let first = rig.run(&ask(&path), &root);
    assert_eq!(files_of(&first).len(), SAMPLES, "{first}");
    assert!(
        rig.seen.borrow()[0]
            .iter()
            .any(|a| a.starts_with("label:Съешь")),
        "the font draws a sample in its own script"
    );
    // A root that takes no new folder proves the hit makes no work folder, so it copies nothing.
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o500)).unwrap();
    iomount::test_reset();
    let again = rig.run(&ask(&path), &root);
    std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(again, first);
    assert_eq!(rig.jobs.get(), 1, "a hit runs no job");
    assert_eq!(
        iomount::test_calls(),
        3,
        "a hit resolves, reads verified facts, and rechecks the selection"
    );
}

#[test]
fn a_superseded_request_copies_nothing_and_runs_no_job() {
    let d = TestDir::new("font-remote-superseded");
    let remote = d.dir("remote");
    let root = d.dir("cache");
    let path = remote.join("Inter.ttf");
    std::fs::write(&path, b"placeholder").unwrap();
    let _mount = fake_remote_mount(&remote);
    let rig = Rig::new();
    let lane: &'static AtomicU64 = Box::leak(Box::new(AtomicU64::new(0)));
    let (old, new) = (Turn::take(lane), Turn::take(lane));
    let run = |turn| {
        answer(
            &ask(&path),
            &rig.mime,
            &rig.aliases,
            &root,
            "magick",
            turn,
            &mut |_, _, work, _| {
                rig.jobs.set(rig.jobs.get() + 1);
                for i in 0..SAMPLES {
                    std::fs::write(work.dir.join(format!("{}.png", i)), PNG).unwrap();
                }
                Ok(())
            },
        )
    };
    let dropped = run(old);
    assert_eq!(field_str(&dropped, "err").as_deref(), Some("cancelled"));
    assert_eq!(rig.jobs.get(), 0, "a superseded request draws nothing");
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "no leftovers");
    let kept = run(new);
    assert_eq!(files_of(&kept).len(), SAMPLES, "the newest draws: {kept}");
}

#[test]
fn a_remote_alias_retargeted_after_staging_does_not_publish_the_old_selection() {
    let d = TestDir::new("font-remote-retargeted");
    let remote = d.dir("remote");
    let root = d.join("cache");
    let path = remote.join("Inter.ttf");
    let first = remote.join("first.ttf");
    let second = remote.join("second.ttf");
    let original = font_with(&[(0x20, 0x7e)]);
    fs::write(&first, &original).unwrap();
    fs::write(&second, font_with(&[(0x20, 0x40)])).unwrap();
    std::os::unix::fs::symlink(&first, &path).unwrap();
    let _mount = fake_remote_mount(&remote);
    let rig = Rig::new();

    let rejected = answer(
        &ask(&path),
        &rig.mime,
        &rig.aliases,
        &root,
        "magick",
        turn(),
        &mut |_, staged, work, _| {
            assert_eq!(fs::read(staged).unwrap(), original);
            fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(&second, &path).unwrap();
            for i in 0..SAMPLES {
                fs::write(work.dir.join(format!("{i}.png")), PNG).unwrap();
            }
            Ok(())
        },
    );
    assert_eq!(field_str(&rejected, "err").as_deref(), Some(CHANGED_FONT));
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
}
