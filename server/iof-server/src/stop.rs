//! How a copy told to stop leaves without failing a request (IOF-416, IOF-417): the signals
//! that tell it, and what the parts of the server that end by themselves wait on. See
//! "Stopping" in the server design.

use tokio::signal::unix::{Signal, SignalKind, signal};
use tokio::sync::watch;

/// The signals that tell the server to stop: SIGTERM, which a supervisor sends, and SIGINT,
/// which Ctrl-C sends.
pub(crate) struct Signals {
    terminate: Signal,
    interrupt: Signal,
}

impl Signals {
    /// Listens for them from now on, in place of the system ending the process.
    pub(crate) fn listen() -> Result<Self, String> {
        let listen = |kind| {
            signal(kind).map_err(|error| format!("cannot listen for the signal to stop: {error}"))
        };
        Ok(Self {
            terminate: listen(SignalKind::terminate())?,
            interrupt: listen(SignalKind::interrupt())?,
        })
    }

    /// Waits for the next of either.
    pub(crate) async fn next(&mut self) {
        tokio::select! {
            _ = self.terminate.recv() => {}
            _ = self.interrupt.recv() => {}
        }
    }
}

/// Whether the server has been told to stop. Work that repeats starts nothing new once it
/// has, and ends when what it has under way is done.
#[derive(Clone)]
pub(crate) struct Stop(watch::Receiver<bool>);

impl Stop {
    /// One that is told through the sender. A sender dropped before it tells never does.
    pub(crate) fn new() -> (watch::Sender<bool>, Self) {
        let (tell, told) = watch::channel(false);
        (tell, Self(told))
    }

    /// One that is never told, for work that runs until its task is dropped.
    pub(crate) fn never() -> Self {
        Self::new().1
    }

    pub(crate) fn is_told(&self) -> bool {
        *self.0.borrow()
    }

    /// Waits until it is told.
    pub(crate) async fn told(&self) {
        if self.0.clone().wait_for(|told| *told).await.is_err() {
            std::future::pending().await
        }
    }
}
