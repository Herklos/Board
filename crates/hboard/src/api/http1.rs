//! HTTP/1 accept loop for the daemon.
//!
//! Axum's `serve` does not expose hyper's HTTP/1 builder. Two defaults matter
//! here (DN-42): `half_close` is false, so a client that shuts its write half
//! after a complete request gets no response, and `max_headers` is 100, so
//! one more header field is an empty 431 that never reaches our handlers.

use std::convert::Infallible;
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::time::Duration;

use axum::extract::{ConnectInfo, Request};
use axum::response::Response;
use axum::Router;
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use tokio::net::{TcpListener, TcpStream};

use crate::hlog;

/// Header fields the parser will accept. Above this, hyper answers 431 with
/// an empty body. The app's own cap is lower, so a flood that fits here gets
/// our JSON refusal instead.
const PARSER_MAX_HEADERS: usize = 1024;

/// Serve `app` until `shutdown` completes, then stop accepting and drain
/// connections that are already running.
///
/// Each accepted socket's peer address is inserted as [`ConnectInfo`], the
/// same extension axum's make service used to insert.
///
/// # Errors
///
/// Returns `Ok` after `shutdown` completes and connections that were already
/// accepted have finished. An `accept` error is logged and retried (a reset
/// connection immediately, anything else after one second); it does not stop
/// the loop.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    let (signal_tx, signal_rx) = tokio::sync::watch::channel(());
    tokio::spawn(async move {
        shutdown.await;
        drop(signal_rx);
    });
    let (close_tx, close_rx) = tokio::sync::watch::channel(());

    loop {
        let accepted = tokio::select! {
            result = listener.accept() => result,
            () = signal_tx.closed() => break,
        };
        let (stream, peer) = match accepted {
            Ok(pair) => pair,
            Err(err) if is_connection_error(&err) => continue,
            Err(err) => {
                hlog!(
                    Warn,
                    "accept_error",
                    serde_json::json!({ "err": err.to_string() })
                );
                tokio::select! {
                    () = tokio::time::sleep(Duration::from_secs(1)) => {}
                    () = signal_tx.closed() => break,
                }
                continue;
            }
        };
        let app = app.clone();
        let close_rx = close_rx.clone();
        let signal_tx = signal_tx.clone();
        tokio::spawn(async move {
            drive_connection(stream, peer, app, signal_tx).await;
            drop(close_rx);
        });
    }

    drop(close_rx);
    drop(listener);
    close_tx.closed().await;
    Ok(())
}

async fn drive_connection(
    stream: TcpStream,
    peer: SocketAddr,
    app: Router,
    signal_tx: tokio::sync::watch::Sender<()>,
) {
    let service = hyper::service::service_fn(move |req: hyper::Request<Incoming>| {
        let app = app.clone();
        dispatch(app, peer, req)
    });
    let io = TokioIo::new(stream);
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder.half_close(true).max_headers(PARSER_MAX_HEADERS);
    // The connection future is large. Box it so this task's future stays small.
    let mut conn = Box::pin(builder.serve_connection(io, service));
    let mut signaled = false;
    loop {
        tokio::select! {
            result = conn.as_mut() => {
                if let Err(err) = result {
                    hlog!(Debug, "connection_closed", serde_json::json!({ "err": err.to_string() }));
                }
                break;
            }
            () = signal_tx.closed(), if !signaled => {
                signaled = true;
                conn.as_mut().graceful_shutdown();
            }
        }
    }
}

fn dispatch(
    mut app: Router,
    peer: SocketAddr,
    req: hyper::Request<Incoming>,
) -> Pin<Box<dyn Future<Output = Result<Response, Infallible>> + Send>> {
    Box::pin(async move {
        let mut req: Request = req.map(axum::body::Body::new);
        req.extensions_mut().insert(ConnectInfo(peer));
        std::future::poll_fn(|cx| {
            <Router as tower_service::Service<Request>>::poll_ready(&mut app, cx)
        })
        .await?;
        <Router as tower_service::Service<Request>>::call(&mut app, req).await
    })
}

fn is_connection_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}
