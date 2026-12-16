//! Each simulated process owns a Shell and clock and exchanges requests through its own inbox.
use async_channel::{Receiver, Sender};
use flea::ipc::wire::{Reply, Request};
use std::{
    collections::BTreeMap,
    io::{Error, ErrorKind, Result},
    sync::{Arc, Mutex},
};

type Message = (Request, Sender<Reply>);
pub(super) type Inbox = Receiver<Message>;

#[derive(Clone, Default)]
pub(super) struct Network(Arc<Mutex<BTreeMap<u32, Sender<Message>>>>);

impl Network {
    pub fn connect(&self, pid: u32) -> (SimBus, Inbox) {
        let (send, receive) = async_channel::unbounded();
        assert!(self.0.lock().unwrap().insert(pid, send).is_none());
        (
            SimBus {
                network: self.clone(),
                pid,
            },
            receive,
        )
    }

    pub fn disconnect(&self, pid: u32) {
        self.0.lock().unwrap().remove(&pid);
    }
}

#[derive(Clone, Default)]
pub(super) struct SimBus {
    network: Network,
    pub pid: u32,
}

impl SimBus {
    pub fn peers(&self) -> impl Iterator<Item = u32> + use<> {
        let peers: Vec<_> = self.network.0.lock().unwrap().keys().copied().collect();
        peers.into_iter()
    }

    pub async fn call(&self, pid: u32, request: Request) -> Result<Reply> {
        let route = self.network.0.lock().unwrap().get(&pid).cloned();
        let route = route.ok_or(ErrorKind::ConnectionRefused)?;
        let (send, receive) = async_channel::bounded(1);
        route
            .try_send((request, send))
            .map_err(|_| ErrorKind::ConnectionReset)?;
        receive
            .recv()
            .await
            .map_err(|_| Error::from(ErrorKind::ConnectionReset))
    }
}
