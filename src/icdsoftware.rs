use super::{driven, Manifest};
use crate::vulkan::{is_hasvk_intel, parse_hex_id, PCI_VENDOR_AMD, PCI_VENDOR_INTEL};
use std::path::Path;

// The device id's high byte for Intel's Gen9 and later, which ANV drives. An id missing here only keeps Lavapipe.
const ANV_FAMILIES: [u8; 21] = [
    0x19, 0x59, 0x5a, 0x1a, 0x31, 0x3e, 0x87, 0x9b, // Skylake to Comet Lake
    0x8a, 0x9a, 0x4c, 0x46, 0xa7, // Ice Lake to Raptor Lake
    0x49, 0x4f, 0x56, 0x7d, 0xa8, 0x64, 0xe2, 0xb0, // Arc, Meteor Lake to Panther Lake
];

/// True only where an awake GPU's Vulkan driver is sure to draw. Anything less certain keeps Lavapipe: on a GPU too old for
/// both Vulkan and storage buffers in OpenGL, it is all that opens a window.
pub(super) fn unneeded(pci: &Path, awake: &[(u32, u32)], manifests: &[Manifest]) -> bool {
    let sure = |gpu: &(u32, u32)| match gpu.0 {
        PCI_VENDOR_INTEL => gpu.1 <= 0xffff && ANV_FAMILIES.contains(&((gpu.1 >> 8) as u8)) && !is_hasvk_intel(*gpu) && bound_to(pci, *gpu, &["i915", "xe"]),
        // radv drives every GPU of the amdgpu kernel driver, and none of the older radeon one.
        PCI_VENDOR_AMD => bound_to(pci, *gpu, &["amdgpu"]),
        _ => false,
    };
    awake.iter().any(|gpu| sure(gpu) && driven(manifests, &[*gpu]))
}

// A GPU handed to a virtual machine keeps its PCI ids here, but vfio-pci holds it and nothing on this host can draw on it.
fn bound_to(pci: &Path, gpu: (u32, u32), drivers: &[&str]) -> bool {
    let Ok(devices) = std::fs::read_dir(pci) else { return false };
    let id = |device: &Path, name: &str| std::fs::read_to_string(device.join(name)).ok().and_then(|text| parse_hex_id(&text));
    devices.flatten().map(|entry| entry.path()).any(|device| {
        id(&device, "vendor") == Some(gpu.0)
            && id(&device, "device") == Some(gpu.1)
            && std::fs::read_link(device.join("driver")).is_ok_and(|link| link.file_name().is_some_and(|name| drivers.iter().any(|driver| name == *driver)))
    })
}
