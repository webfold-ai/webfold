//! The accept loop. Written by hand (rather than `axum::serve`) so that each connection gets a
//! header-read timeout, a bounded header buffer and a connection-count slot, which are the
//! protections against slow and numerous clients.

use crate::app::{router, AppState, Peer};
use crate::limits::ConnLimits;
use axum::Extension;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tower::ServiceExt as _;

/// Runs the gateway on `listener` until `shutdown` resolves, then stops accepting. Open
/// connections are dropped with the runtime; the caller closes the Computers.
pub async fn serve(
    state: Arc<AppState>,
    listener: TcpListener,
    shutdown: impl Future<Output = ()>,
) {
    let conns = ConnLimits::new(state.cfg.max_connections, state.cfg.max_connections_per_ip);
    let app = router(state.clone());
    let header_timeout = state.cfg.header_read_timeout();
    tokio::pin!(shutdown);
    loop {
        let (stream, addr) = tokio::select! {
            r = listener.accept() => match r {
                Ok(x) => x,
                Err(e) => {
                    tracing::warn!(error = %e, "accept failed");
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    continue;
                }
            },
            () = &mut shutdown => break,
        };
        let Some(guard) = conns.acquire(addr.ip()) else {
            drop(stream); // over the connection limit: refuse by closing
            continue;
        };
        let _ = stream.set_nodelay(true);
        let svc = app.clone().layer(Extension(Peer(addr)));
        tokio::spawn(async move {
            let _guard = guard;
            let io = TokioIo::new(stream);
            let service = TowerToHyperService::new(svc.map_request(
                |r: hyper::Request<hyper::body::Incoming>| r.map(axum::body::Body::new),
            ));
            let conn = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(header_timeout)
                .max_buf_size(32 * 1024)
                .keep_alive(true)
                .serve_connection(io, service)
                .with_upgrades();
            if let Err(e) = conn.await {
                tracing::debug!(error = %e, "connection ended");
            }
        });
    }
}

/// Binds `addr`.
pub async fn bind(addr: SocketAddr) -> std::io::Result<TcpListener> {
    TcpListener::bind(addr).await
}
