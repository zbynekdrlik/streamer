use std::io::{Error, Result};
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::serve::ListenerExt;
use tokio::net::TcpListener;
use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::oneshot;
use tokio::time::sleep;
use tracing::{info, warn};

/// How long the open requests may still take after the server was asked to stop. A WebSocket never ends by itself.
const LAST_REQUESTS: Duration = Duration::from_secs(2);

/// Listens at the address and serves until the process is asked to stop.
pub async fn run(listen: SocketAddr, router: Router) -> Result<()> {
    let refused = |e: Error| Error::new(e.kind(), format!("cannot listen at {listen}: {e}"));
    let listener = TcpListener::bind(listen).await.map_err(refused)?;
    info!("listening at http://{}", listener.local_addr()?);
    let mut stop = signal(SignalKind::terminate())?;
    serve(listener, router, async move {
        tokio::select! {
            _ = stop.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        info!("stopping");
    })
    .await
}

/// Serves until `stop` is ready.
pub async fn serve(
    listener: TcpListener,
    router: Router,
    stop: impl Future<Output = ()> + Send + 'static,
) -> Result<()> {
    let service = router.into_make_service_with_connect_info::<SocketAddr>();
    // Else the second of two small messages waits 40 ms, until the first one is confirmed. Without it all works too.
    let listener = listener.tap_io(|stream| drop(stream.set_nodelay(true)));
    let (stopping, stopped) = oneshot::channel::<()>();
    let server = axum::serve(listener, service).with_graceful_shutdown(async move {
        stop.await;
        let _ = stopping.send(());
    });
    let too_long = async {
        let _ = stopped.await;
        sleep(LAST_REQUESTS).await;
    };
    tokio::select! {
        ended = server.into_future() => ended,
        () = too_long => {
            warn!("a client did not finish in time");
            Ok(())
        }
    }
}
