//! A bounded, explicitly joined frame worker. Exactly one owned state is
//! handed to the worker and returned; no scheduler or resource container is
//! involved in the transport.
use std::thread::{self, JoinHandle};

pub struct FrameWorker<T: Send + 'static> {
    outbound: async_channel::Sender<T>,
    inbound: async_channel::Receiver<T>,
    join: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> FrameWorker<T> {
    pub fn spawn(
        name: &str,
        state: T,
        mut update: impl FnMut(&mut T) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (outbound, work) = async_channel::bounded::<T>(1);
        let (returned, inbound) = async_channel::bounded::<T>(1);
        // The initial state must be received by the caller before its first
        // dispatch, just like each subsequently returned frame.
        returned
            .send_blocking(state)
            .ok()
            .expect("fresh worker channel");
        let join = thread::Builder::new().name(name.into()).spawn(move || {
            while let Ok(mut state) = work.recv_blocking() {
                update(&mut state);
                if returned.send_blocking(state).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self {
            outbound,
            inbound,
            join: Some(join),
        })
    }

    pub async fn receive(&self) -> Option<T> {
        self.inbound.recv().await.ok()
    }
    pub fn dispatch(&self, state: T) -> Result<(), T> {
        self.outbound.send_blocking(state).map_err(|error| error.0)
    }
    pub fn close(&self) {
        self.outbound.close();
    }
    pub fn join(&mut self) -> std::thread::Result<()> {
        self.close();
        match self.join.take() {
            Some(join) => join.join(),
            None => Ok(()),
        }
    }
}

impl<T: Send + 'static> Drop for FrameWorker<T> {
    fn drop(&mut self) {
        self.close();
        // Closing the return channel releases a worker even if the caller
        // abandons ownership. Normal shutdown receives the final state first.
        self.inbound.close();
        let _ = self.join();
    }
}
