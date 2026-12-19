//! nl80211, the kernel's Wi-Fi configuration interface: what a card can do,
//! and the interfaces the radio modes set up on it (AWDL-2).
//!
//! The queries ([`Nl80211::wiphy`], [`Nl80211::interface`],
//! [`Nl80211::regdom`]) need no privileges, so the probe runs as anyone. The
//! changes need `CAP_NET_ADMIN`.

use std::io;

use crate::radio::types::MacAddr;

use crate::radio::netlink::{as_str, as_u32, attr, attrs, Attrs, Genl, NLM_F_DUMP};

const CMD_GET_WIPHY: u8 = 1;
const CMD_SET_WIPHY: u8 = 2;
const CMD_GET_INTERFACE: u8 = 5;
const CMD_SET_INTERFACE: u8 = 6;
const CMD_NEW_INTERFACE: u8 = 7;
const CMD_DEL_INTERFACE: u8 = 8;
const CMD_START_AP: u8 = 15;
const CMD_REQ_SET_REG: u8 = 27;
const CMD_GET_REG: u8 = 31;
const CMD_JOIN_IBSS: u8 = 43;
const CMD_LEAVE_IBSS: u8 = 44;
const CMD_DISCONNECT: u8 = 48;

const ATTR_WIPHY: u16 = 1;
const ATTR_WIPHY_NAME: u16 = 2;
const ATTR_IFINDEX: u16 = 3;
const ATTR_IFNAME: u16 = 4;
const ATTR_IFTYPE: u16 = 5;
const ATTR_MAC: u16 = 6;
const ATTR_BEACON_INTERVAL: u16 = 12;
const ATTR_DTIM_PERIOD: u16 = 13;
const ATTR_BEACON_HEAD: u16 = 14;
const ATTR_BEACON_TAIL: u16 = 15;
const ATTR_WIPHY_BANDS: u16 = 22;
const ATTR_MNTR_FLAGS: u16 = 23;
const ATTR_SUPPORTED_IFTYPES: u16 = 32;
const ATTR_REG_ALPHA2: u16 = 33;
const ATTR_BSS_BASIC_RATES: u16 = 36;
const ATTR_WIPHY_FREQ: u16 = 38;
const ATTR_WIPHY_CHANNEL_TYPE: u16 = 39;
const ATTR_SSID: u16 = 52;
const ATTR_AUTH_TYPE: u16 = 53;
const ATTR_FREQ_FIXED: u16 = 60;
const ATTR_AP_ISOLATE: u16 = 96;
const ATTR_INTERFACE_COMBINATIONS: u16 = 120;
const ATTR_SOFTWARE_IFTYPES: u16 = 121;
const ATTR_HIDDEN_SSID: u16 = 126;
const ATTR_FEATURE_FLAGS: u16 = 143;
const ATTR_CHANNEL_WIDTH: u16 = 159;
const ATTR_CENTER_FREQ1: u16 = 160;
const ATTR_SPLIT_WIPHY_DUMP: u16 = 174;
const ATTR_WIPHY_SELF_MANAGED_REG: u16 = 216;
const ATTR_MLO_LINKS: u16 = 312;

const BAND_ATTR_FREQS: u16 = 1;
const FREQ_ATTR_FREQ: u16 = 1;
const FREQ_ATTR_DISABLED: u16 = 2;
const FREQ_ATTR_NO_IR: u16 = 3;
const FREQ_ATTR_RADAR: u16 = 5;

const COMB_LIMITS: u16 = 1;
const COMB_MAXNUM: u16 = 2;
const COMB_NUM_CHANNELS: u16 = 4;
const LIMIT_MAX: u16 = 1;
const LIMIT_TYPES: u16 = 2;

const MNTR_FLAG_OTHER_BSS: u16 = 4;
const MNTR_FLAG_ACTIVE: u16 = 6;
const CHAN_HT20: u32 = 1;
const CHAN_WIDTH_20: u32 = 1;
const AUTHTYPE_OPEN_SYSTEM: u32 = 0;
const HIDDEN_SSID_NOT_IN_USE: u32 = 0;
const FEATURE_ACTIVE_MONITOR: u32 = 1 << 17;

#[cfg(test)]
mod tests;

mod types;
pub use types::{Channel, Combination, IfType, Interface, Kind, Wiphy};

mod socket;
pub use socket::Nl80211;
#[cfg(test)]
use socket::{go_beacon, GO_SSID};
