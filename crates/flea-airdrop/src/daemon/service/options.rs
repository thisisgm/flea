pub struct Options {
    pub bus: Option<String>,
    pub polkit: bool,
}

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "com.thisisgm.flea.AirDrop.Error")]
pub enum ApiError {
    #[zbus(error)]
    ZBus(zbus::Error),
    Busy(String),
    NotNow(String),
    NoRadio(String),
    StaleLease(String),
    NotAuthorized(String),
}

impl From<zbus::fdo::Error> for ApiError {
    fn from(error: zbus::fdo::Error) -> Self {
        Self::ZBus(error.into())
    }
}
