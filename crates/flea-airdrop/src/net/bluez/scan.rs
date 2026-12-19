use super::*;

use futures_util::StreamExt;
use zbus::fdo::PropertiesProxy;
use zbus::{message::Type, MatchRule, MessageStream};

#[derive(Debug)]
pub struct Wake {
    pub device: OwnedObjectPath,
    pub advert: crate::proto::ble::ParsedAdvert,
    pub rssi: Option<i16>,
}

/// Discovers LE manufacturers on one adapter without stopping other clients' sessions.
pub struct Scanner {
    adapter: BluezAdvertiser,
    changes: MessageStream,
}

impl Scanner {
    pub async fn start(adapter: BluezAdvertiser) -> io::Result<Self> {
        let matches = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender("org.bluez")
            .map_err(io::Error::other)?
            .interface(PROPERTIES)
            .map_err(io::Error::other)?
            .member("PropertiesChanged")
            .map_err(io::Error::other)?
            .path_namespace(adapter.adapter.as_str())
            .map_err(io::Error::other)?
            .build();
        let changes = MessageStream::for_match_rule(matches, &adapter.conn, Some(64))
            .await
            .map_err(io::Error::other)?;
        let filter = HashMap::from([
            ("Transport", Value::from("le")),
            ("DuplicateData", Value::from(true)),
        ]);
        adapter
            .conn
            .call_method(
                Some("org.bluez"),
                &adapter.adapter,
                Some(ADAPTER),
                "SetDiscoveryFilter",
                &(filter,),
            )
            .await
            .map_err(io::Error::other)?;
        adapter
            .conn
            .call_method(
                Some("org.bluez"),
                &adapter.adapter,
                Some(ADAPTER),
                "StartDiscovery",
                &(),
            )
            .await
            .map_err(io::Error::other)?;
        Ok(Self { adapter, changes })
    }

    pub async fn next(&mut self) -> Option<Wake> {
        while let Some(Ok(message)) = self.changes.next().await {
            let header = message.header();
            let Some(path) = header.path() else { continue };
            let Ok((interface, values, _)) =
                message
                    .body()
                    .deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>()
            else {
                continue;
            };
            if interface != "org.bluez.Device1" {
                continue;
            }
            let properties = PropertiesProxy::builder(&self.adapter.conn)
                .destination("org.bluez")
                .ok()?
                .path(path.as_str())
                .ok()?
                .build()
                .await
                .ok()?;
            let company = match values.get("ManufacturerData") {
                Some(value) => value.try_clone().ok(),
                None => properties
                    .get("org.bluez.Device1".try_into().ok()?, "ManufacturerData")
                    .await
                    .ok(),
            };
            let Some(data) =
                company.and_then(|value| HashMap::<u16, OwnedValue>::try_from(value).ok())
            else {
                continue;
            };
            let Some(payload) = data
                .get(&APPLE_COMPANY_ID)
                .and_then(|value| value.try_clone().ok())
                .and_then(|value| Vec::<u8>::try_from(value).ok())
            else {
                continue;
            };
            if let Ok(Some(advert)) = Advert::parse_manufacturer_data(&payload) {
                return Some(Wake {
                    device: OwnedObjectPath::from(path.to_owned()),
                    advert,
                    rssi: values
                        .get("RSSI")
                        .and_then(|value| value.downcast_ref::<i16>().ok()),
                });
            }
        }
        None
    }

    pub async fn stop(self) -> zbus::Result<()> {
        self.adapter
            .conn
            .call_method(
                Some("org.bluez"),
                &self.adapter.adapter,
                Some(ADAPTER),
                "StopDiscovery",
                &(),
            )
            .await?;
        Ok(())
    }
}
