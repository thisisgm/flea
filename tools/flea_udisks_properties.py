"""UDisks object properties and error names shared by drive and volume commands."""

REMOVABLE_BUSES = ("usb", "sdio", "ieee1394")
BLOCK_IFACE = "org.freedesktop.UDisks2.Block"
DRIVE_IFACE = "org.freedesktop.UDisks2.Drive"
FILESYSTEM_IFACE = "org.freedesktop.UDisks2.Filesystem"
ENCRYPTED_IFACE = "org.freedesktop.UDisks2.Encrypted"
PARTITION_IFACE = "org.freedesktop.UDisks2.Partition"
TABLE_IFACE = "org.freedesktop.UDisks2.PartitionTable"


def cached(proxy, name):
    if proxy is None:
        return None
    value = proxy.get_cached_property(name)
    return value.unpack() if value is not None else None


# A D-Bus ay as text, bytes or a list of ints and nothing else, the rule tools/flea-portal reads its ay options by.
def bytestring(value):
    if isinstance(value, bytes):
        raw = value
    elif isinstance(value, list):
        try:
            raw = bytes(value)
        except (TypeError, ValueError):
            return ""
    else:
        return ""
    return raw.split(b"\0", 1)[0].decode("utf-8", "replace")


# One block device as plain data: the gi proxy stays at the edge, every decision below reads this.
def block_info(obj):
    proxy = obj.get_interface(BLOCK_IFACE)
    if proxy is None:
        return None
    crypt = obj.get_interface(ENCRYPTED_IFACE)
    fs = obj.get_interface(FILESYSTEM_IFACE)
    partition = obj.get_interface(PARTITION_IFACE)
    return {"Device": bytestring(cached(proxy, "Device")),
            "Size": cached(proxy, "Size") or 0,
            "Drive": cached(proxy, "Drive") or "/",
            "HintSystem": cached(proxy, "HintSystem"),
            "HintIgnore": cached(proxy, "HintIgnore"),
            "IdUsage": cached(proxy, "IdUsage") or "",
            "IdType": cached(proxy, "IdType") or "",
            "IdLabel": cached(proxy, "IdLabel") or "",
            "HintName": cached(proxy, "HintName") or "",
            "ReadOnly": cached(proxy, "ReadOnly") is True,
            "Filesystem": fs is not None,
            "PartitionType": cached(partition, "Type") or "",
            "PartitionNumber": cached(partition, "Number") or 0,
            "PartitionTable": obj.get_interface(TABLE_IFACE) is not None,
            "Encrypted": crypt is not None,
            "Backing": cached(proxy, "CryptoBackingDevice") or "/",
            "Cleartext": (cached(crypt, "CleartextDevice") or "/") if crypt is not None else "/",
            "MountPoints": [bytestring(mount) for mount in cached(fs, "MountPoints") or []] if fs is not None else []}


def drive_info(proxy):
    if proxy is None:
        return None
    return {"HintSystem": cached(proxy, "HintSystem"),
            "Removable": cached(proxy, "Removable"),
            "MediaRemovable": cached(proxy, "MediaRemovable"),
            "ConnectionBus": cached(proxy, "ConnectionBus"),
            "Model": cached(proxy, "Model"),
            "CanPowerOff": cached(proxy, "CanPowerOff"),
            "Ejectable": cached(proxy, "Ejectable"),
            "Serial": cached(proxy, "Serial")}


def error_name(error):
    # The machine half of a D-Bus failure, GDBus.Error:<name>: <prose>; the prose is the daemon's language and is never read.
    text = str(getattr(error, "message", error))
    marker = "GDBus.Error:"
    if marker not in text:
        return ""
    return text.split(marker, 1)[1].split(":")[0]


def busy_name(name):
    return "Busy" in name or "Mounted" in name


def denied_name(name):
    return "NotAuthorized" in name or "Dismissed" in name or "AuthFailed" in name


def needs_lock(block):
    # Only an unlocked volume has a cleartext device to lock; a locked or plain block has none.
    return block["Encrypted"] and block["Cleartext"] != "/"
