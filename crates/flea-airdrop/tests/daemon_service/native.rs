//! A radio the kernel runs, which receiving shares with browses and sends.

use super::*;

/// The fake radio, as if the kernel ran it: Wi-Fi stays up beside it.
struct Native(Fake);

impl Backend for Native {
    async fn up(&mut self) -> Result<Link, Error> {
        let mut link = self.0.up().await?;
        link.backend = "native";
        Ok(link)
    }

    async fn down(&mut self) -> Result<(), Error> {
        self.0.down().await
    }

    async fn recover(&mut self) -> Result<(), Error> {
        self.0.recover().await
    }
}

#[tokio::test]
async fn receiving_turns_on_beside_a_browse_only_on_a_native_radio() {
    timeout(DEADLINE, async {
        let dir = tempfile::tempdir().unwrap();
        let (_bus, address, observer) = private_bus(dir.path()).await;
        let (stop, service) =
            start_service(Native(Fake::new(dir.path())), &address, &observer).await;
        // One window's menu browses, and another turns Receiving on.
        let first = api::radio(&observer).await.unwrap();
        let (browse, _) = first.acquire_shared(60).await.unwrap();
        let window = api::connect(Some(&address)).await.unwrap();
        let second = api::radio(&window).await.unwrap();
        let (radio, _) = second.acquire(600).await.unwrap();
        let (receive, _) = second.acquire_shared(600).await.unwrap();

        // A second one that wants it whole is refused, before the browse goes and after.
        let busy = |error: zbus::Error| api::api_error(&error).unwrap().0 == "Busy";
        assert!(busy(first.acquire(60).await.unwrap_err()));
        assert!(busy(first.acquire_detached(60).await.unwrap_err()));
        first.release(browse).await.unwrap();
        assert!(busy(first.acquire(60).await.unwrap_err()));
        assert!(second.lease_active(radio).await.unwrap());
        assert!(second.lease_active(receive).await.unwrap());

        second.release(receive).await.unwrap();
        second.release(radio).await.unwrap();
        // One held past its owner's exit stays the only one.
        let (detached, _) = first.acquire_detached(60).await.unwrap();
        assert!(busy(second.acquire(60).await.unwrap_err()));
        first.release(detached).await.unwrap();
        let calls = std::fs::read_to_string(dir.path().join("owly-fake/calls")).unwrap();
        assert_eq!(calls, "up\ndown\n".repeat(2), "one session for all three");
        stop.send(()).unwrap();
        service.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}
