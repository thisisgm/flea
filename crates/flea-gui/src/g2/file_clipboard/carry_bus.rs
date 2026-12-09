//! Socket work runs on the background executor, never on a frame or a pointer callback.
use super::{carry_clock::CarryClock, carry_wire::Offer};
use flea::ipc::wire::{Reply, Request};

#[cfg(not(test))]
use flea::ipc::{client, endpoint};

#[derive(Clone, Default)]
pub(super) struct Bus {
    #[cfg(test)]
    pub sim: super::carry_sim::SimBus,
}

pub(super) fn request(function: &str, arguments: Vec<String>) -> Request {
    Request::Call {
        target: "flea".into(),
        function: function.into(),
        arguments,
    }
}

impl Bus {
    #[cfg(not(test))]
    pub fn pid(&self) -> u32 {
        std::process::id()
    }

    #[cfg(test)]
    pub fn pid(&self) -> u32 {
        self.sim.pid
    }

    pub async fn call(&self, pid: u32, function: &str, arguments: Vec<String>) -> Option<Reply> {
        #[cfg(not(test))]
        let reply = sockets()?
            .into_iter()
            .find(|(peer, _)| *peer == pid)
            .and_then(|(_, path)| client::exchange(&path, &request(function, arguments)).ok());
        #[cfg(test)]
        let reply = self.sim.call(pid, request(function, arguments)).await.ok();
        reply.filter(|reply| reply.code == 0)
    }

    pub async fn fetch(&self, pid: u32, token: &str, clock: &impl CarryClock) -> Option<Offer> {
        let reply = self.call(pid, "carryPeek", vec![token.into()]).await?;
        let offer = Offer::decode(&reply.stdout, clock)?;
        (offer.pid == pid && (token.is_empty() || offer.token == token)).then_some(offer)
    }

    pub async fn discover(&self, clock: &impl CarryClock) -> Vec<Offer> {
        #[cfg(not(test))]
        let peers = sockets()
            .unwrap_or_default()
            .into_iter()
            .map(|(pid, _)| pid);
        #[cfg(test)]
        let peers = self.sim.peers();
        let mut offers = Vec::new();
        for pid in peers.filter(|pid| *pid != self.pid()) {
            if let Some(offer) = self.fetch(pid, "", clock).await {
                offers.push(offer);
            }
        }
        offers
    }

    #[cfg(not(test))]
    pub async fn broadcast(&self, function: &str, arguments: Vec<String>) {
        let Some(peers) = sockets() else {
            return;
        };
        let request = request(function, arguments);
        // A stalled peer does not delay delivery to the other live windows.
        std::thread::scope(|scope| {
            for (pid, path) in &peers {
                if *pid != self.pid() {
                    let request = &request;
                    scope.spawn(move || {
                        let _ = client::exchange(path, request);
                    });
                }
            }
        });
    }

    #[cfg(test)]
    pub async fn broadcast(&self, function: &str, arguments: Vec<String>) {
        for pid in self.sim.peers().filter(|pid| *pid != self.pid()) {
            let _ = self
                .sim
                .call(pid, request(function, arguments.clone()))
                .await;
        }
    }
}

#[cfg(not(test))]
fn sockets() -> Option<Vec<(u32, std::path::PathBuf)>> {
    endpoint::runtime()
        .and_then(|root| endpoint::instances(&root))
        .ok()
}
