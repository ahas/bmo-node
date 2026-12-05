//! How the service stops (docs/api.md, 「Stopping」): told by a signal, it stops accepting, ends its event
//! streams and gives the calls under way a bounded time to finish.

use std::future::{Future, IntoFuture};
use std::io;
use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};

use crate::{Service, app};

/// How long the calls under way are given to finish once the service is told to stop.
pub const DRAIN: Duration = Duration::from_secs(30);

/// How a drain ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drained {
  /// Every connection closed within the time given.
  Finished,
  /// The time given ran out with a call still under way, which ends with the process.
  Cut,
}

/// A future that ends once the process is told to stop: SIGTERM, as systemd stops the unit, or SIGINT
/// from a terminal. Both are taken from the moment this returns, so neither ends the process unhandled.
pub fn told_to_stop() -> io::Result<impl Future<Output = ()> + Send + 'static> {
  let mut terminate = signal(SignalKind::terminate())?;
  let mut interrupt = signal(SignalKind::interrupt())?;

  Ok(async move {
    tokio::select! {
      _ = terminate.recv() => {}
      _ = interrupt.recv() => {}
    }
  })
}

/// The service's routes served on `listener` and on the machine's socket beside its port until
/// `stop` ends, then drained: the roads closed to new callers, the event streams ended, an idle
/// connection closed, and a call under way given `drain` to finish.
pub async fn serve(
  listener: TcpListener,
  service: Arc<Service>,
  stop: impl Future<Output = ()>,
  drain: Duration,
) -> io::Result<Drained> {
  let stopping = service.stopping.clone();
  let draining = stopping.clone();
  // Both roads answer this router: the listener's address, and the machine's socket beside its
  // port. The span is the bound the drain below keeps as well, so a road ends its own answers even
  // where this loop has already reported the cut.
  let served = bmo_app_transport::serving(listener, app(service))
    .with_graceful_shutdown(async move { draining.cancelled().await })
    .with_stop_grace(drain)
    .into_future();
  let mut served = pin!(served);

  tokio::select! {
    ended = &mut served => return ended.map(|()| Drained::Finished),
    () = stop => stopping.cancel(),
  }

  // The roads' own grace ends on the same span, so where both are ready at once the span having run
  // out is what is reported: a call cut by a road's grace is a cut call.
  tokio::select! {
    biased;
    () = tokio::time::sleep(drain) => Ok(Drained::Cut),
    ended = served => ended.map(|()| Drained::Finished),
  }
}
