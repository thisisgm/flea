use super::{driven, Gpu, Manifest};
use crate::vulkan::{is_hasvk_intel, PCI_VENDOR_AMD, PCI_VENDOR_INTEL};

// The device id's high byte for Intel's Gen9 and later, which ANV drives. An id missing here only keeps Lavapipe.
const ANV_FAMILIES: [u8; 21] = [
    0x19, 0x59, 0x5a, 0x1a, 0x31, 0x3e, 0x87, 0x9b, // Skylake to Comet Lake
    0x8a, 0x9a, 0x4c, 0x46, 0xa7, // Ice Lake to Raptor Lake
    0x49, 0x4f, 0x56, 0x7d, 0xa8, 0x64, 0xe2, 0xb0, // Arc, Meteor Lake to Panther Lake
];

/// True only where an awake GPU's Vulkan driver is sure to draw. Anything less certain keeps Lavapipe: on a GPU too old for
/// both Vulkan and storage buffers in OpenGL, it is all that opens a window.
pub(super) fn unneeded(gpus: &[Gpu], manifests: &[Manifest]) -> bool {
    let sure = |gpu: &Gpu| match gpu.id {
        (PCI_VENDOR_INTEL, device) => {
            let anv = device <= 0xffff && ANV_FAMILIES.contains(&((device >> 8) as u8));
            anv && !is_hasvk_intel(gpu.id) && gpu.bound_to(&["i915", "xe"])
        }
        // radv drives every GPU of the amdgpu kernel driver, and none of the older radeon one.
        (PCI_VENDOR_AMD, _) => gpu.bound_to(&["amdgpu"]),
        _ => false,
    };
    gpus.iter().any(|gpu| !gpu.asleep && sure(gpu) && driven(manifests, &[gpu.id]))
}
