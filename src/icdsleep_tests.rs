use super::*;
use crate::backend::testdir::TestDir;

const AMD: (u32, u32) = (0x1002, 0x15bf);
const RTX: (u32, u32) = (0x10de, 0x28a1);
const RADEON_DGPU: (u32, u32) = (0x1002, 0x744c);
const XE: (u32, u32) = (0x8086, 0xa7a0);
const NVIDIA: &str = "{\"ICD\":{\"library_path\":\"libGLX_nvidia.so.0\"}}\n";
const RADEON: &str = "{\"ICD\":{\"library_path\":\"libvulkan_radeon.so\"}}\n";
const INTEL: &str = "{\"ICD\":{\"library_path\":\"libvulkan_intel.so\"}}\n";
const LAVAPIPE: &str = "{\"ICD\":{\"library_path\":\"libvulkan_lvp.so\"}}\n";

// Sample: 0000:01:00.0, a display controller whose power/runtime_status reads "suspended".
fn pci_gpu(pci: &Path, slot: &str, gpu: (u32, u32), status: Option<&str>) -> PathBuf {
    let dir = pci.join(slot);
    std::fs::create_dir_all(dir.join("power")).unwrap();
    std::os::unix::fs::symlink("../../../bus/pci", dir.join("subsystem")).unwrap();
    std::fs::write(dir.join("class"), "0x030000\n").unwrap();
    std::fs::write(dir.join("vendor"), format!("0x{:04x}\n", gpu.0)).unwrap();
    std::fs::write(dir.join("device"), format!("0x{:04x}\n", gpu.1)).unwrap();
    if let Some(status) = status {
        std::fs::write(dir.join("power/runtime_status"), format!("{status}\n")).unwrap();
    }
    dir
}

// A card and its render node link to the PCI device as sysfs does, with each connector's status.
fn drm_gpu(drm: &Path, card: &str, render: &str, device: &Path, connectors: &[(&str, &str)]) {
    for node in [card, render] {
        std::fs::create_dir_all(drm.join(node)).unwrap();
        std::os::unix::fs::symlink(device, drm.join(node).join("device")).unwrap();
    }
    for (connector, status) in connectors {
        let dir = drm.join(format!("{card}-{connector}"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("status"), format!("{status}\n")).unwrap();
    }
}

fn icd_dir(t: &TestDir, radeon: bool) -> PathBuf {
    let icd = t.dir("root/vulkan/icd.d");
    for (name, body) in [
        ("nvidia_icd.json", NVIDIA),
        ("intel_icd.x86_64.json", INTEL),
        ("lvp_icd.x86_64.json", LAVAPIPE),
    ] {
        std::fs::write(icd.join(name), body).unwrap();
    }
    if radeon {
        std::fs::write(icd.join("radeon_icd.x86_64.json"), RADEON).unwrap();
    }
    icd
}

// The reported laptop: Hyprland on a lit 780M, the RTX 4050 in runtime suspend with its HDMI port empty.
fn laptop(t: &TestDir, status: Option<&str>, hdmi: &str) -> (PathBuf, PathBuf, PathBuf) {
    hybrid(t, (AMD, RTX), status, hdmi)
}

// A lit iGPU on its panel beside a dGPU in the given power state, each with its PCI device and DRM nodes.
fn hybrid(
    t: &TestDir,
    (inner, outer): ((u32, u32), (u32, u32)),
    status: Option<&str>,
    hdmi: &str,
) -> (PathBuf, PathBuf, PathBuf) {
    let (pci, drm) = (t.dir("pci"), t.dir("drm"));
    let igpu = pci_gpu(&pci, "0000:c4:00.0", inner, Some("active"));
    let dgpu = pci_gpu(&pci, "0000:01:00.0", outer, status);
    drm_gpu(
        &drm,
        "card0",
        "renderD128",
        &igpu,
        &[("eDP-1", "connected"), ("DP-1", "disconnected")],
    );
    drm_gpu(&drm, "card1", "renderD129", &dgpu, &[("HDMI-A-1", hdmi)]);
    (pci, drm, icd_dir(t, true))
}

// The idle NVIDIA rule stays off here, so only the asleep rule can drop the dGPU.
fn asleep_rule(pci: &Path, drm: &Path, icd: &Path) -> (Vec<String>, bool) {
    unused_manifests(pci, drm, &[icd.to_path_buf()], false, true)
}

// The launch decision with only these variables set.
fn decide(
    pci: &Path,
    drm: &Path,
    roots: &[PathBuf],
    pairs: &[(&str, &str)],
) -> (Option<String>, bool) {
    let var = |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| OsString::from(value))
    };
    decide_exclusion(var, pci, drm, roots)
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[test]
fn an_asleep_dgpu_beside_a_lit_igpu_loses_its_driver_and_the_igpu_keeps_its_own() {
    let t = TestDir::new("icdsleep-laptop");
    let (pci, drm, icd) = laptop(&t, Some("suspended"), "disconnected");
    assert_eq!(
        asleep_rule(&pci, &drm, &icd),
        (
            vec![
                "nvidia_icd.json".to_string(),
                "intel_icd.x86_64.json".to_string()
            ],
            true
        )
    );
    // The same box with the rule off keeps NVIDIA's driver, so the rule alone made the difference.
    assert_eq!(
        unused_manifests(&pci, &drm, std::slice::from_ref(&icd), false, false),
        (vec!["intel_icd.x86_64.json".to_string()], false)
    );
}

#[test]
fn an_awake_dgpu_keeps_its_driver() {
    for status in [
        Some("active"),
        Some("resuming"),
        Some("suspending"),
        Some(""),
        None,
    ] {
        let t = TestDir::new("icdsleep-awake");
        let (pci, drm, icd) = laptop(&t, status, "disconnected");
        assert_eq!(
            asleep_rule(&pci, &drm, &icd),
            (vec!["intel_icd.x86_64.json".to_string()], false),
            "{status:?}"
        );
    }
}

#[test]
fn a_suspended_dgpu_lighting_a_display_keeps_its_driver() {
    let t = TestDir::new("icdsleep-external");
    let (pci, drm, icd) = laptop(&t, Some("suspended"), "connected");
    assert_eq!(
        asleep_rule(&pci, &drm, &icd),
        (vec!["intel_icd.x86_64.json".to_string()], false)
    );
}

#[test]
fn the_only_gpu_keeps_its_driver_even_when_suspended() {
    let t = TestDir::new("icdsleep-only");
    let (pci, drm) = (t.dir("pci"), t.dir("drm"));
    let dgpu = pci_gpu(&pci, "0000:01:00.0", RTX, Some("suspended"));
    drm_gpu(
        &drm,
        "card0",
        "renderD128",
        &dgpu,
        &[("DP-1", "disconnected")],
    );
    let icd = icd_dir(&t, true);
    assert_eq!(
        asleep_rule(&pci, &drm, &icd),
        (
            vec![
                "intel_icd.x86_64.json".to_string(),
                "radeon_icd.x86_64.json".to_string()
            ],
            false
        )
    );
    // Every GPU asleep is the same: none is dropped, so no box is left with Lavapipe alone.
    let igpu = pci_gpu(&pci, "0000:c4:00.0", AMD, Some("suspended"));
    drm_gpu(&drm, "card1", "renderD129", &igpu, &[]);
    assert_eq!(
        asleep_rule(&pci, &drm, &icd),
        (vec!["intel_icd.x86_64.json".to_string()], false)
    );
}

#[test]
fn an_awake_gpu_with_no_hardware_driver_here_keeps_the_asleep_one() {
    let t = TestDir::new("icdsleep-undriven");
    let (pci, drm, _) = laptop(&t, Some("suspended"), "disconnected");
    let icd = t.dir("bare/vulkan/icd.d");
    for (name, body) in [
        ("nvidia_icd.json", NVIDIA),
        ("lvp_icd.x86_64.json", LAVAPIPE),
    ] {
        std::fs::write(icd.join(name), body).unwrap();
    }
    assert_eq!(asleep_rule(&pci, &drm, &icd), (Vec::<String>::new(), false));
}

// A DRM card that is the same GPU but reads awake keeps it, so neither loop can add a GPU back or drop one alone.
#[test]
fn a_gpu_is_asleep_only_when_every_device_naming_it_is() {
    let t = TestDir::new("icdsleep-both-loops");
    let (pci, drm, icd) = laptop(&t, Some("suspended"), "disconnected");
    let other = pci_gpu(&t.dir("elsewhere"), "0000:02:00.0", RTX, Some("active"));
    drm_gpu(&drm, "card2", "renderD130", &other, &[]);
    assert_eq!(
        asleep_rule(&pci, &drm, &icd),
        (vec!["intel_icd.x86_64.json".to_string()], false)
    );
}

#[test]
fn a_connected_connector_that_resolves_to_no_device_makes_nothing_asleep() {
    let t = TestDir::new("icdsleep-unresolved");
    let (pci, drm, icd) = laptop(&t, Some("suspended"), "disconnected");
    let lit = sleep::lit_devices(&drm, &cards::read(&drm).unwrap()).unwrap();
    assert_eq!(lit.len(), 1);
    std::fs::create_dir_all(drm.join("card7-DP-9")).unwrap();
    std::fs::write(drm.join("card7-DP-9/status"), "connected\n").unwrap();
    assert_eq!(sleep::lit_devices(&drm, &cards::read(&drm).unwrap()), None);
    // The rule itself then keeps the suspended RTX's driver, since an unresolved display could be on it.
    assert_eq!(
        asleep_rule(&pci, &drm, &icd),
        (names(&["intel_icd.x86_64.json"]), false)
    );
}

#[test]
fn the_keep_switch_and_a_prime_offload_request_keep_an_asleep_dgpu() {
    let t = TestDir::new("icdsleep-decide");
    let (pci, drm, _) = laptop(&t, Some("suspended"), "disconnected");
    let roots = [t.dir("root")];
    let launch = |pairs: &[(&str, &str)]| decide(&pci, &drm, &roots, pairs);
    assert_eq!(
        launch(&[]),
        (
            Some("nvidia_icd.json,intel_icd.x86_64.json".to_string()),
            true
        )
    );
    for pairs in [
        &[("FLEA_VK_KEEP_NVIDIA", "1")][..],
        &[("DRI_PRIME", "1")][..],
        &[("__NV_PRIME_RENDER_OFFLOAD", "1")][..],
    ] {
        assert_eq!(
            launch(pairs),
            (Some("intel_icd.x86_64.json".to_string()), false),
            "{pairs:?}"
        );
    }
    // An operator's own driver choice still wins outright.
    assert_eq!(
        launch(&[("VK_LOADER_DRIVERS_DISABLE", "*intel*")]),
        (None, false)
    );
}

// The compositor names a GPU the idle rule cannot resolve, so only the asleep rule can drop the suspended RTX.
#[test]
fn an_asleep_dgpu_loses_its_driver_where_the_idle_rule_declines() {
    let t = TestDir::new("icdsleep-unresolved-primary");
    let roots = [t.dir("root")];
    let link = t.dir("dev").join("amd-igpu");
    let pairs = [("AQ_DRM_DEVICES", link.to_str().unwrap())];
    let (pci, drm, _) = laptop(&t, Some("suspended"), "disconnected");
    let var = |name: &str| (name == pairs[0].0).then(|| OsString::from(pairs[0].1));
    assert!(!idle::nvidia_idle(var, &drm, cards::read(&drm).as_ref()));
    assert_eq!(
        decide(&pci, &drm, &roots, &pairs),
        (
            Some("nvidia_icd.json,intel_icd.x86_64.json".to_string()),
            true
        )
    );
    // The same RTX awake keeps its driver, so the asleep rule alone dropped it.
    let t = TestDir::new("icdsleep-unresolved-primary-awake");
    let roots = [t.dir("root")];
    let (pci, drm, _) = laptop(&t, Some("active"), "disconnected");
    assert_eq!(
        decide(&pci, &drm, &roots, &pairs),
        (Some("intel_icd.x86_64.json".to_string()), false)
    );
}

#[test]
fn an_asleep_radeon_beside_a_lit_intel_igpu_loses_its_driver() {
    let t = TestDir::new("icdsleep-intel-radeon");
    let (pci, drm, icd) = hybrid(&t, (XE, RADEON_DGPU), Some("suspended"), "disconnected");
    assert_eq!(
        asleep_rule(&pci, &drm, &icd),
        (names(&["nvidia_icd.json", "radeon_icd.x86_64.json"]), false)
    );
    // With the rule off the Radeon keeps its driver, and Intel's stays in both.
    assert_eq!(
        unused_manifests(&pci, &drm, std::slice::from_ref(&icd), false, false),
        (names(&["nvidia_icd.json"]), false)
    );
}

// The filter is per vendor, so an awake AMD iGPU keeps radv even while the AMD dGPU beside it sleeps.
#[test]
fn an_asleep_dgpu_keeps_a_driver_its_awake_same_vendor_igpu_needs() {
    let t = TestDir::new("icdsleep-same-vendor");
    let (pci, drm, icd) = hybrid(&t, (AMD, RADEON_DGPU), Some("suspended"), "disconnected");
    let (dropped, nvidia) = asleep_rule(&pci, &drm, &icd);
    assert!(!dropped.contains(&"radeon_icd.x86_64.json".to_string()));
    assert_eq!(
        (dropped, nvidia),
        (names(&["nvidia_icd.json", "intel_icd.x86_64.json"]), false)
    );
}
