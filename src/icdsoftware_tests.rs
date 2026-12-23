// Lavapipe goes only where a GPU's own driver is sure to draw.
use super::*;
use crate::vulkan::{PCI_VENDOR_AMD, PCI_VENDOR_INTEL};
use crate::backend::testdir::TestDir;

const LAVAPIPE: &str = "lvp.json";

// The GPUs with their kernel drivers ("" for none, "xe asleep" for one in runtime suspend), and the Vulkan drivers a desktop installs, minus the one left out.
fn dropped(case: &str, gpus: &[((u32, u32), &str)], missing: &str) -> bool {
    let t = TestDir::new(&format!("icdsoftware-{case}"));
    let (pci, drm, icd) = (t.dir("pci"), t.dir("drm"), t.dir("icd.d"));
    for (slot, (gpu, kernel)) in gpus.iter().enumerate() {
        let device = t.dir(&format!("pci/0000:0{slot}:00.0"));
        for (name, value) in [("class", 0x030000), ("vendor", gpu.0), ("device", gpu.1)] {
            std::fs::write(device.join(name), format!("{value:#06x}\n")).unwrap();
        }
        let (kernel, asleep) = kernel.strip_suffix(" asleep").map_or((*kernel, false), |kernel| (kernel, true));
        if !kernel.is_empty() {
            std::os::unix::fs::symlink(format!("../../../bus/pci/drivers/{kernel}"), device.join("driver")).unwrap();
        }
        let power = t.dir(&format!("pci/0000:0{slot}:00.0/power"));
        std::fs::write(power.join("runtime_status"), if asleep { "suspended\n" } else { "active\n" }).unwrap();
    }
    for library in ["intel", "intel_hasvk", "radeon", "nouveau", "lvp"].iter().filter(|name| **name != missing) {
        let body = format!("{{\"ICD\":{{\"library_path\":\"libvulkan_{library}.so\"}}}}");
        std::fs::write(icd.join(format!("{library}.json")), body).unwrap();
    }
    absent_vendor_manifests(&pci, &drm, &[icd]).iter().any(|name| name == LAVAPIPE)
}

#[test]
fn a_gpu_its_own_driver_surely_draws_on_needs_no_lavapipe() {
    for (case, gpu, kernel) in [
        ("skylake", (PCI_VENDOR_INTEL, 0x1916), "i915"),
        ("raptor-lake", (PCI_VENDOR_INTEL, 0xa7a0), "i915"),
        ("arc", (PCI_VENDOR_INTEL, 0x56a0), "xe"),
        ("radeon", (PCI_VENDOR_AMD, 0x13c0), "amdgpu"),
    ] {
        assert!(dropped(case, &[(gpu, kernel)], ""), "{case}");
    }
}

#[test]
fn any_doubt_keeps_lavapipe() {
    for (case, gpu, kernel, missing) in [
        ("sandy-bridge", (PCI_VENDOR_INTEL, 0x0126), "i915", ""),
        ("gm45", (PCI_VENDOR_INTEL, 0x2a42), "i915", ""),
        ("pineview", (PCI_VENDOR_INTEL, 0xa011), "i915", ""),
        ("cherryview", (PCI_VENDOR_INTEL, 0x22b0), "i915", ""),
        ("arc-in-a-guest", (PCI_VENDOR_INTEL, 0x56a0), "vfio-pci", ""),
        ("arc-without-a-driver", (PCI_VENDOR_INTEL, 0x56a0), "", ""),
        ("radeon-without-a-driver", (PCI_VENDOR_AMD, 0x13c0), "", ""),
        ("radeon-in-a-guest", (PCI_VENDOR_AMD, 0x13c0), "vfio-pci", ""),
        ("terascale", (PCI_VENDOR_AMD, 0x68c0), "radeon", ""),
        ("nvidia", (PCI_VENDOR_NVIDIA, 0x28b8), "nouveau", ""),
        ("intel-uninstalled", (PCI_VENDOR_INTEL, 0xa7a0), "i915", "intel"),
        ("radeon-uninstalled", (PCI_VENDOR_AMD, 0x13c0), "amdgpu", "radeon"),
    ] {
        assert!(!dropped(case, &[(gpu, kernel)], missing), "{case}");
    }
}

// The guest's Arc keeps its ids on the host, whose own Sandy Bridge draws through Lavapipe alone.
#[test]
fn a_gpu_lent_to_a_virtual_machine_does_not_speak_for_the_host() {
    let sandy_bridge = ((PCI_VENDOR_INTEL, 0x0126), "i915");
    let arc = (PCI_VENDOR_INTEL, 0x56a0);
    assert!(!dropped("sandy-bridge-lends-arc", &[sandy_bridge, (arc, "vfio-pci")], ""));
    assert!(dropped("sandy-bridge-keeps-arc", &[sandy_bridge, (arc, "xe")], ""));
}

// The compositor's GPU is the awake one, so a sleeping Arc's driver proves nothing about what draws here.
#[test]
fn a_sleeping_gpu_does_not_speak_for_the_awake_one() {
    let sandy_bridge = ((PCI_VENDOR_INTEL, 0x0126), "i915");
    let arc = (PCI_VENDOR_INTEL, 0x56a0);
    assert!(!dropped("sandy-bridge-arc-asleep", &[sandy_bridge, (arc, "xe asleep")], ""));
    assert!(dropped("sandy-bridge-arc-awake", &[sandy_bridge, (arc, "xe")], ""));
}
