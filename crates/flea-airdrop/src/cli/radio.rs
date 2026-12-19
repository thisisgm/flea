use std::io;
use std::net::{Ipv6Addr, SocketAddrV6};
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};

use crate::daemon::api::{self, LinkInfo, RadioProxy};
use crate::net::bluez::BluezAdvertiser;
use crate::radio::native_brcm;
use crate::radio::rundir::{RunDir, RUN_DIR};

use super::Failure;

pub const PORT: u16 = 8770;

pub struct Lease {
    pub id: u64,
    pub link: LinkInfo,
    proxy: Option<RadioProxy<'static>>,
    owned: bool,
}

impl Lease {
    pub async fn acquire(seconds: u32, reuse: bool) -> Result<Self, Failure> {
        let proxy = match tokio::time::timeout(Duration::from_secs(3), connect()).await {
            Ok(Ok(proxy)) => proxy,
            _ => return Self::fallback(),
        };
        Self::acquire_on(proxy, seconds, reuse).await
    }

    pub(super) async fn acquire_on(
        proxy: RadioProxy<'static>,
        seconds: u32,
        reuse: bool,
    ) -> Result<Self, Failure> {
        let acquire = async {
            if reuse {
                proxy.acquire_shared(seconds).await
            } else {
                proxy.acquire(seconds).await
            }
        };
        let result = tokio::time::timeout(Duration::from_secs(60), acquire).await;
        let (id, dict) = match result {
            Ok(Ok(link)) => link,
            Ok(Err(error)) if api::unreachable(&error) => return Self::fallback(),
            Ok(Err(error))
                if api::api_error(&error).is_some_and(|(code, _)| code == "NotAuthorized") =>
            {
                return Err(Failure::new(4, "no_radio", error));
            }
            Ok(Err(error)) if api::api_error(&error).is_some_and(|(code, _)| code == "Busy") => {
                return Err(Failure::new(3, "busy", error));
            }
            Ok(Err(error)) => return Err(Failure::new(3, "no_radio", error)),
            Err(error) => return Err(Failure::new(3, "timeout", error)),
        };
        Ok(Self {
            id,
            link: decode(dict)?,
            proxy: Some(proxy),
            owned: true,
        })
    }

    async fn existing(proxy: RadioProxy<'static>) -> Result<Self, Failure> {
        let attempt = async {
            let first = proxy.lease().await?;
            let dict = proxy.link().await?;
            let current = proxy.lease().await?;
            Ok::<_, zbus::Error>((first, current, dict))
        };
        let (first, current, dict) = tokio::time::timeout(Duration::from_secs(2), attempt)
            .await
            .map_err(Failure::radio)?
            .map_err(Failure::radio)?;
        if first == 0 || first != current {
            return Err(Failure::radio("No active AirDrop lease."));
        }
        Ok(Self {
            id: first,
            link: decode(dict)?,
            proxy: Some(proxy),
            owned: false,
        })
    }

    fn fallback() -> Result<Self, Failure> {
        let found = native_brcm::local().ok_or_else(|| {
            Failure::radio("The AirDrop service and native awdl0 are unavailable.")
        })?;
        Ok(Self {
            id: 0,
            link: LinkInfo {
                backend: "native".into(),
                interface: "awdl0".into(),
                index: found.index,
                mac: found.mac.to_string(),
                address: found.address.to_string(),
                announce: None,
            },
            proxy: None,
            owned: false,
        })
    }

    pub fn address(&self) -> io::Result<SocketAddrV6> {
        let ip = self
            .link
            .address
            .parse::<Ipv6Addr>()
            .map_err(io::Error::other)?;
        if !ip.is_unicast_link_local() || self.link.index == 0 {
            return Err(io::Error::other(
                "AirDrop requires a scoped link-local address.",
            ));
        }
        Ok(SocketAddrV6::new(ip, PORT, 0, self.link.index))
    }

    pub async fn rssi(&self, id: &str) -> Option<i16> {
        let proxy = self.proxy.as_ref()?;
        let peers = tokio::time::timeout(Duration::from_millis(200), proxy.peers())
            .await
            .ok()?
            .ok()?;
        peers.iter().find_map(|peer| {
            let mac = peer.get("mac")?.downcast_ref::<&str>().ok()?;
            if mac == id {
                peer.get("rssi")?.downcast_ref::<i16>().ok()
            } else {
                None
            }
        })
    }

    pub async fn release(self) -> Result<(), Failure> {
        if let Some(proxy) = self.proxy.filter(|_| self.owned) {
            let result = tokio::time::timeout(Duration::from_secs(30), proxy.release(self.id))
                .await
                .map_err(Failure::radio)?;
            if let Err(error) = result
                && api::api_error(&error).is_none_or(|(code, _)| code != "StaleLease")
            {
                return Err(Failure::radio(error));
            }
        }
        Ok(())
    }

    pub async fn announce(&self, dns: Vec<u8>) {
        let Some(proxy) = self
            .proxy
            .as_ref()
            .filter(|_| self.owned && self.link.backend == "native")
        else {
            std::future::pending::<()>().await;
            return;
        };
        let Ok(address) = self.address() else { return };
        let Ok(mac) = self.link.mac.parse() else {
            return;
        };
        let mut sequence = 0u16;
        loop {
            if let Ok(frame) = crate::radio::announce::build(mac, *address.ip(), sequence, &dns) {
                let result = tokio::time::timeout(
                    Duration::from_secs(2),
                    proxy.announce_frame(self.id, frame),
                )
                .await;
                if let Ok(Err(error)) = result {
                    tracing::debug!("Native mDNS announcement: {error}");
                    break;
                }
            }
            sequence = sequence.wrapping_add(1);
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
        std::future::pending::<()>().await;
    }

    async fn expires_in(&self) -> u32 {
        match &self.proxy {
            Some(proxy) => tokio::time::timeout(Duration::from_secs(1), proxy.expires_in())
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or(0),
            None => 0,
        }
    }

    pub async fn ended(&self) -> String {
        let Some(proxy) = &self.proxy else {
            std::future::pending::<()>().await;
            unreachable!();
        };
        if let Ok(mut stream) = proxy.receive_lease_ended().await {
            if matches!(proxy.lease_active(self.id).await, Ok(true)) {
                while let Some(signal) = stream.next().await {
                    if let Ok(args) = signal.args()
                        && args.lease == self.id
                    {
                        return args.reason;
                    }
                }
            }
            if let Ok((id, reason)) = proxy.last_end().await
                && id == self.id
            {
                return reason;
            }
        }
        "service-unavailable".into()
    }
}

fn decode(
    dict: std::collections::HashMap<String, zbus::zvariant::OwnedValue>,
) -> Result<LinkInfo, Failure> {
    LinkInfo::from_dict(&dict)
        .ok_or_else(|| Failure::radio("The radio service returned an invalid link."))
}

async fn connect() -> zbus::Result<RadioProxy<'static>> {
    api::radio(&api::connect(None).await?).await
}

pub async fn doctor() -> Value {
    let probe = async {
        let proxy = connect().await.ok()?;
        let text = proxy.probe().await.ok()?;
        serde_json::from_str::<Value>(&text).ok()
    };
    let (report, bluez) = tokio::join!(
        tokio::time::timeout(Duration::from_secs(5), probe),
        tokio::time::timeout(Duration::from_secs(3), BluezAdvertiser::new()),
    );
    let served = report.as_ref().is_ok_and(Option::is_some);
    let mut report = match report.ok().flatten() {
        Some(Value::Object(report)) => report,
        _ => {
            let caps =
                tokio::task::spawn_blocking(|| native_brcm::capabilities(RunDir::new(RUN_DIR)));
            let result = tokio::time::timeout(Duration::from_secs(4), caps).await;
            match result
                .ok()
                .and_then(Result::ok)
                .and_then(|caps| serde_json::to_value(caps).ok())
            {
                Some(Value::Object(report)) => report,
                _ => serde_json::Map::new(),
            }
        }
    };
    if report.get("disabled") == Some(&Value::Bool(true)) {
        report.insert("status".into(), json!("disabled"));
    }
    let native = native_brcm::local().is_some();
    let ready = native
        || served
            && report.get("hardware") == Some(&Value::Bool(true))
            && report
                .get("missing")
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty);
    if !served && !native {
        let missing = report.entry("missing").or_insert(json!([]));
        if let Some(items) = missing.as_array_mut() {
            items.push(json!({"id":"backend","say":"The AirDrop radio service is unavailable."}));
        }
    }
    report.insert("event".into(), json!("doctor"));
    report.insert(
        "bluez".into(),
        json!(bluez.is_ok_and(|result| result.is_ok())),
    );
    report.insert("ready".into(), json!(ready));
    Value::Object(report)
}

pub async fn status(config: super::config::Config) -> Value {
    let active = tokio::time::timeout(Duration::from_secs(3), async {
        Lease::existing(connect().await.map_err(Failure::radio)?).await
    })
    .await
    .ok()
    .and_then(Result::ok);
    let report = if active.is_none() {
        doctor().await
    } else {
        Value::Null
    };
    let expires_in = match &active {
        Some(lease) => lease.expires_in().await,
        None => 0,
    };
    let receiving = super::receive::active();
    let configured_dir = config.dir_configured.then(|| config.dir.clone());
    let config = receiving.as_ref().unwrap_or(&config);
    json!({
        "event": "status",
        "backend": active.as_ref().map(|lease| json!(lease.link.backend)).unwrap_or_else(|| report["backend"].clone()),
        "ready": active.is_some() || report["ready"] == true,
        "radio": if active.is_some() || native_brcm::local().is_some() { "on" } else { "off" },
        "receiving": receiving.is_some(),
        "audience": config.audience,
        "name": config.name,
        "dir": config.dir,
        "configured_dir": configured_dir,
        "lease": active.as_ref().map_or(0, |lease| lease.id),
        "expires_in": expires_in,
    })
}

mod control;
pub use control::{down, up};
