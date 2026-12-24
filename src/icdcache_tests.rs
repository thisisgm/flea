use super::*;
use crate::backend::testdir::TestDir;

const INTEL: &str = r#"{"ICD":{"library_path":"libvulkan_intel.so"}}"#;
const HASVK: &str = r#"{"ICD":{"library_path":"libvulkan_intel_hasvk.so"}}"#;

fn write(path: PathBuf, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

// One Intel GPU and its two drivers, with the kernel's text files beside them.
struct Machine {
    dir: TestDir,
    roots: Vec<PathBuf>,
}

impl Machine {
    fn new(name: &str) -> Self {
        let dir = TestDir::new(name);
        write(dir.join("boot_id"), "boot one\n");
        write(dir.join("flea"), "program");
        let machine = Self {
            roots: vec![dir.join("share"), dir.join("none")],
            dir,
        };
        machine.gpu("0000:00:02.0", "card1", ("0x8086", "0xa780"));
        machine.manifest("intel_icd.json", INTEL);
        machine.manifest("intel_hasvk_icd.json", HASVK);
        machine
    }

    fn gpu(&self, slot: &str, card: &str, (vendor, device): (&str, &str)) {
        for folder in [format!("pci/{slot}"), format!("drm/{card}/device")] {
            let folder = self.dir.join(&folder);
            write(folder.join("class"), "0x030000");
            write(folder.join("vendor"), vendor);
            write(folder.join("device"), device);
            write(folder.join("uevent"), "DRIVER=i915\n");
        }
        let subsystem = self.dir.join(&format!("drm/{card}/device/subsystem"));
        std::os::unix::fs::symlink("/sys/bus/pci", subsystem).unwrap();
    }

    fn manifest(&self, name: &str, text: &str) {
        write(self.dir.join("share/vulkan/icd.d").join(name), text);
    }

    fn cache(&self) -> PathBuf {
        self.dir.join("cache/flea/icd-filter")
    }

    fn decide(&self, set: &[(&str, &str)]) -> Choice {
        let (boot, program) = (self.dir.join("boot_id"), self.dir.join("flea"));
        let (pci, drm) = (self.dir.join("pci"), self.dir.join("drm"));
        let places = Places {
            boot: &boot,
            program: &program,
            pci: &pci,
            drm: &drm,
            roots: &self.roots,
        };
        let var = |name: &str| {
            let found = set.iter().find(|(key, _)| *key == name);
            found.map(|(_, value)| OsString::from(value))
        };
        decide(var, &places, Some(self.cache()))
    }

    // Another valid answer in the file, so an answer read from it is told apart from a scan.
    fn plant(&self) {
        let text = std::fs::read_to_string(self.cache()).unwrap();
        assert!(text.contains("false intel_hasvk_icd.json\n"), "{text}");
        let planted = text.replace("intel_hasvk_icd.json\n", "planted.json\n");
        std::fs::write(self.cache(), planted).unwrap();
    }
}

fn filter(choice: Choice) -> String {
    choice.0.unwrap_or_default()
}

#[test]
fn an_unchanged_machine_reuses_the_answer() {
    let machine = Machine::new("icdcache-hit");
    assert_eq!(filter(machine.decide(&[])), "intel_hasvk_icd.json");
    machine.plant();
    assert_eq!(filter(machine.decide(&[])), "planted.json");
}

type Change = (&'static str, fn(&Machine));

#[test]
fn every_change_runs_the_scan_again() {
    let changes: [Change; 8] = [
        ("boot", |machine| {
            write(machine.dir.join("boot_id"), "boot two\n")
        }),
        ("program", |machine| {
            write(machine.dir.join("flea"), "newer program")
        }),
        ("manifest", |machine| {
            machine.manifest("intel_icd.json", &format!("{INTEL}\n"))
        }),
        ("new-manifest", |machine| {
            machine.manifest("virtio_icd.json", "{}")
        }),
        ("driver", |machine| {
            write(machine.dir.join("drm/card1/device/uevent"), "DRIVER=xe\n")
        }),
        ("runtime-status", |machine| {
            // Pad to 4096 bytes to match real Linux sysfs st_size = PAGE_SIZE.
            let padded = format!("suspended\n{}", " ".repeat(4096 - "suspended\n".len()));
            write(
                machine.dir.join("drm/card1/device/power/runtime_status"),
                &padded,
            )
        }),
        ("connector", |machine| {
            write(machine.dir.join("drm/card1-DP-1/status"), "connected")
        }),
        ("pci", |machine| {
            write(machine.dir.join("pci/0000:01:00.0/class"), "0x010000")
        }),
    ];
    for (name, change) in changes {
        let machine = Machine::new(&format!("icdcache-{name}"));
        machine.decide(&[]);
        machine.plant();
        change(&machine);
        assert_ne!(filter(machine.decide(&[])), "planted.json", "{name}");
    }
}

#[test]
fn an_operator_choice_never_reads_the_kept_answer() {
    let machine = Machine::new("icdcache-operator");
    machine.decide(&[]);
    machine.plant();
    for name in ["VK_DRIVER_FILES", "VK_ADD_DRIVER_FILES", DISABLE] {
        assert_eq!(
            machine.decide(&[(name, "x.json")]),
            (None, false, false),
            "{name}"
        );
    }
    assert_ne!(
        filter(machine.decide(&[("FLEA_GPUI_BACKEND", "gl")])),
        "planted.json"
    );
    write(machine.roots[0].join(SETTINGS_FILE), "{}");
    assert_eq!(machine.decide(&[]), (None, false, false));
}

#[test]
fn a_second_gpu_is_asked_about_at_every_launch() {
    let machine = Machine::new("icdcache-two");
    machine.gpu("0000:01:00.0", "card2", ("0x10de", "0x27e0"));
    machine.decide(&[]);
    assert!(!machine.cache().exists());
}

#[test]
fn a_damaged_or_foreign_file_is_never_believed() {
    let machine = Machine::new("icdcache-damage");
    machine.decide(&[]);
    let good = std::fs::read_to_string(machine.cache()).unwrap();
    let cases = [
        good.replace("intel_hasvk_icd.json\n", "*\n"),
        good.replace(
            "intel_hasvk_icd.json\n",
            &format!("{}\n", vec!["a.json"; 17].join(",")),
        ),
        good.replace("false ", "maybe "),
        good.replace(HEADER, "flea-icd-filter 2"),
        good[..good.len() - 1].to_string(),
        String::new(),
    ];
    for text in cases {
        std::fs::write(machine.cache(), &text).unwrap();
        assert_eq!(
            filter(machine.decide(&[])),
            "intel_hasvk_icd.json",
            "{text}"
        );
    }
    // A file another program or a newer Flea wrote stays as it is.
    std::fs::write(machine.cache(), "{\"foreign\":true}").unwrap();
    machine.decide(&[]);
    let kept = std::fs::read_to_string(machine.cache()).unwrap();
    assert_eq!(kept, "{\"foreign\":true}");
}

#[test]
fn a_64k_page_sysfs_and_multiple_drm_nodes_keep_a_stable_cache() {
    let machine = Machine::new("icdcache-64k");
    let uevent = format!("DRIVER=i915\n{}", " ".repeat(65536 - "DRIVER=i915\n".len()));
    let power = format!("active\n{}", " ".repeat(65536 - "active\n".len()));
    write(machine.dir.join("drm/card1/device/uevent"), &uevent);
    write(
        machine.dir.join("drm/card1/device/power/runtime_status"),
        &power,
    );
    assert_eq!(filter(machine.decide(&[])), "intel_hasvk_icd.json");
    machine.plant();
    assert_eq!(filter(machine.decide(&[])), "planted.json");

    let drm = machine.dir.join("sorted-drm");
    for node in ["renderD129", "card10", "renderD128", "card2"] {
        std::fs::create_dir_all(drm.join(node)).unwrap();
    }
    write(drm.join("card10-DP-1/status"), "connected\n");
    write(drm.join("card2-eDP-1/status"), "connected\n");
    let read = cards::read(&drm).unwrap();
    assert_eq!(read.nodes, ["card10", "card2", "renderD128", "renderD129"]);
    assert_eq!(read.lit, ["card10", "card2"]);
}
