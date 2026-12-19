use super::*;

#[zbus::proxy(
    interface = "org.freedesktop.PolicyKit1.Authority",
    default_service = "org.freedesktop.PolicyKit1",
    default_path = "/org/freedesktop/PolicyKit1/Authority"
)]
trait Authority {
    fn check_authorization(
        &self,
        subject: &(&str, HashMap<&str, Value<'_>>),
        action_id: &str,
        details: HashMap<&str, &str>,
        flags: u32,
        cancellation_id: &str,
    ) -> zbus::Result<(bool, bool, HashMap<String, String>)>;
}

pub(super) async fn is_root(
    conn: &zbus::Connection,
    who: &OwnedUniqueName,
) -> Result<bool, ApiError> {
    let uid = DBusProxy::new(conn)
        .await?
        .get_connection_unix_user(BusName::from(who.as_ref()))
        .await?;
    Ok(uid == 0)
}

/// Root may; anyone else as polkit says, which may ask them to
/// authenticate.
pub(super) async fn authorized(
    conn: &zbus::Connection,
    who: &OwnedUniqueName,
) -> Result<bool, ApiError> {
    if is_root(conn, who).await? {
        return Ok(true);
    }
    const ALLOW_USER_INTERACTION: u32 = 1;
    let mut subject = HashMap::new();
    subject.insert("name", Value::from(who.as_str()));
    let (ok, _, _) = AuthorityProxy::new(conn)
        .await?
        .check_authorization(
            &("system-bus-name", subject),
            ACQUIRE,
            HashMap::new(),
            ALLOW_USER_INTERACTION,
            "",
        )
        .await
        .map_err(|e| {
            tracing::warn!("asking polkit: {e}");
            ApiError::NotAuthorized(format!("polkit couldn't be asked: {e}"))
        })?;
    Ok(ok)
}
