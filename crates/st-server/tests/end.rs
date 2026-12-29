//! How the server ends: it does not cut an answer off, and nobody holds it up.

use std::future::pending;
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

struct Server {
    address: SocketAddr,
    stop: oneshot::Sender<()>,
    ended: JoinHandle<std::io::Result<()>>,
}

async fn start() -> Server {
    let slow = async || {
        sleep(Duration::from_millis(300)).await;
        "done"
    };
    let router = Router::new().route("/slow", get(slow)).route("/never", get(pending::<()>));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, stopped) = oneshot::channel();
    let ended = tokio::spawn(st_server::serve(listener, router, async { stopped.await.unwrap() }));
    Server { address, stop, ended }
}

/// Gives the connection once the server has the request.
async fn ask(server: &Server, path: &str) -> TcpStream {
    let mut connection = TcpStream::connect(server.address).await.unwrap();
    let text = format!("GET {path} HTTP/1.1\r\nhost: here\r\n\r\n");
    connection.write_all(text.as_bytes()).await.unwrap();
    sleep(Duration::from_millis(100)).await;
    connection
}

async fn end(server: Server) {
    server.stop.send(()).unwrap();
    timeout(Duration::from_secs(10), server.ended).await.expect("it does not end").unwrap().unwrap();
}

#[tokio::test]
async fn a_request_that_runs_gets_its_answer() {
    let server = start().await;
    let mut connection = ask(&server, "/slow").await;
    end(server).await;
    let mut answer = String::new();
    connection.read_to_string(&mut answer).await.unwrap();
    assert!(answer.ends_with("done"), "{answer}");
}

#[tokio::test]
async fn a_request_that_never_ends_does_not_hold_it_up() {
    let server = start().await;
    let _connection = ask(&server, "/never").await;
    end(server).await;
}
