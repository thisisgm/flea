//! Partition type, recovery label, and system mount exclusion tables for device rail parsing.

pub(super) const GPT_HIDDEN: &[&str] = &[
    "c12a7328-f81f-11d2-ba4b-00a0c93ec93b",
    "21686148-6449-6e6f-744e-656564454649",
    "e3c9e316-0b5c-4db8-817d-f92df00215ae",
    "de94bba4-06d1-4d40-a16a-bfd50179d6ac",
    "bc13c2ff-59e6-4262-a352-b275fd6f7172",
    "426f6f74-0000-11aa-aa11-00306543ecac",
    "a19d880f-05fc-4d3b-a006-743f0f84911e",
    "e6d6d379-f507-44c2-a23c-238f2a3df928",
    "69646961-6700-11aa-aa11-00306543ecac",
    "52637672-7900-11aa-aa11-00306543ecac",
];

pub(super) const MBR_HIDDEN: &[i64] = &[
    0x0, 0x5, 0xf, 0x85, 0x11, 0x12, 0x14, 0x16, 0x17, 0x1b, 0x1c, 0x1e, 0x27, 0x3d, 0x84, 0x8d,
    0x8e, 0x90, 0x91, 0x92, 0x93, 0x97, 0x98, 0x9a, 0x9b, 0xab, 0xbb, 0xc2, 0xc3, 0xdd, 0xef, 0xfd,
];

pub(super) const RECOVERY_LABELS: &[&str] = &[
    "Recovery",
    "RECOVERY",
    "Lenovo_Recovery",
    "HP_RECOVERY",
    "Recovery_Partition",
    "DellUtility",
    "DellRestore",
    "IBM_SERVICE",
    "SERVICEV001",
    "SERVICEV002",
    "SYSTEM_RESERVED",
    "System_Reserved",
    "WINRE_DRV",
    "DIAGS",
    "IntelRST",
];

#[rustfmt::skip]
pub(super) const SYSTEM_EXACT: &[&str] = &[
    "/bin", "/boot", "/compat/linux/proc", "/compat/linux/sys", "/etc", "/home", "/lib", "/lib64", "/libexec",
    "/live/cow", "/live/image", "/media", "/mnt", "/net", "/opt", "/rescue", "/root", "/run", "/sbin", "/srv", "/tmp",
    "/usr", "/usr/X11R6", "/usr/local", "/usr/obj", "/usr/ports", "/usr/src", "/usr/xobj", "/var", "/var/crash",
    "/var/local", "/var/log", "/var/log/audit", "/var/mail", "/var/run", "/var/tmp",
];
