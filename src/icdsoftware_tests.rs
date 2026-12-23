// Lavapipe goes only where a GPU's own driver is sure to draw.
use super::*;
use crate::vulkan::{PCI_VENDOR_AMD, PCI_VENDOR_INTEL};
use crate::backend::testdir::TestDir;

const LAVAPIPE: &str = "lvp.json";

// One GPU, its kernel driver, and the Vulkan drivers a desktop installs, minus the ones left out.
fn dropped(case: &str, gpu: (u32, u32), kernel: &str, missing: &str) -> bool {
    let t = TestDir::new(&format!("icdsoftware-{case}"));
    let (pci, drm, icd) = (t.dir("pci"), t.dir("drm"), t.dir("icd.d"));
    let device = t.dir("pci/0000:00:02.0");
    for (name, value) in [("class", 0x030000), ("vendor", gpu.0), ("device", gpu.1)] {
        std::fs::write(device.join(name), format!("{value:#06x}\n")).unwrap();
    }
    std::os::unix::fs::symlink(format!("../../../bus/pci/drivers/{kernel}"), device.join("driver")).unwrap();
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
        assert!(dropped(case, gpu, kernel, ""), "{case}");
    }
}

#[test]
fn any_doubt_keeps_lavapipe() {
    for (case, gpu, kernel, missing) in [
        ("sandy-bridge", (PCI_VENDOR_INTEL, 0x0126), "i915", ""),
        ("gm45", (PCI_VENDOR_INTEL, 0x2a42), "i915", ""),
        ("pineview", (PCI_VENDOR_INTEL, 0xa011), "i915", ""),
        ("cherryview", (PCI_VENDOR_INTEL, 0x22b0), "i915", ""),
        ("terascale", (PCI_VENDOR_AMD, 0x68c0), "radeon", ""),
        ("nvidia", (PCI_VENDOR_NVIDIA, 0x28b8), "nouveau", ""),
        ("intel-uninstalled", (PCI_VENDOR_INTEL, 0xa7a0), "i915", "intel"),
        ("radeon-uninstalled", (PCI_VENDOR_AMD, 0x13c0), "amdgpu", "radeon"),
    ] {
        assert!(!dropped(case, gpu, kernel, missing), "{case}");
    }
}
