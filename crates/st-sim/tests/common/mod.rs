//! A client that talks to the simulator over the network, as every other client does.
#![allow(dead_code)] // Each program of tests uses its part.

use std::net::SocketAddr;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use st_api::{State, StreamerApi};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use wstack_state::{Follower, Heard};

const SOON: Duration = Duration::from_secs(5);

/// `headers` are whole lines. Gives the status and the body.
pub async fn fetch(
    address: SocketAddr,
    method: &str,
    path: &str,
    headers: &str,
    body: Option<Value>,
) -> (u16, String) {
    let (head, body) = fetch_whole(address, method, path, headers, body).await;
    (head[9..12].parse().unwrap(), body)
}

/// Gives the head and the body.
pub async fn fetch_whole(
    address: SocketAddr,
    method: &str,
    path: &str,
    headers: &str,
    body: Option<Value>,
) -> (String, String) {
    let body = body.map(|body| body.to_string()).unwrap_or_default();
    let host = if headers.contains("host:") { "" } else { "host: sim\r\n" };
    let text = format!(
        "{method} {path} HTTP/1.1\r\n{host}{headers}connection: close\r\n\
         content-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut connection = TcpStream::connect(address).await.unwrap();
    connection.write_all(text.as_bytes()).await.unwrap();
    let mut answer = String::new();
    timeout(SOON, connection.read_to_string(&mut answer)).await.expect("no end").unwrap();
    let (head, body) = answer.split_once("\r\n\r\n").expect(&answer);
    (head.into(), body.into())
}

pub async fn get(address: SocketAddr, path: &str) -> Value {
    let (status, text) = fetch(address, "GET", path, "", None).await;
    assert_eq!(status, 200, "{path}: {text}");
    serde_json::from_str(&text).expect(&text)
}

/// Sends a command as the Stream Deck does.
pub async fn post(address: SocketAddr, path: &str, args: Value) -> (u16, Value) {
    let path = format!("/api/v1{path}");
    let (status, text) = fetch(address, "POST", &path, "x-client: companion\r\n", Some(args)).await;
    (status, serde_json::from_str(&text).expect(&text))
}

/// Makes something happen in the simulator.
pub async fn pretend(address: SocketAddr, path: &str, body: Value) -> u16 {
    fetch(address, "PUT", path, "", Some(body)).await.0
}

pub struct Client {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    follower: Follower<StreamerApi>,
    state: Option<State>,
}

impl Client {
    pub async fn connect(address: SocketAddr) -> Self {
        let url = format!("ws://{address}/api/v1/ws");
        let (socket, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        Self { socket, follower: Follower::default(), state: None }
    }

    pub async fn hello(&mut self, client: &str) {
        self.say(json!({"type": "hello", "client": client})).await;
    }

    pub async fn say(&mut self, message: Value) {
        self.socket.send(Message::text(message.to_string())).await.unwrap();
    }

    /// Sends the command and gives the answer, whole.
    pub async fn run(&mut self, name: &str, args: Value) -> Value {
        self.say(json!({"type": "command", "id": name, "name": name, "args": args})).await;
        loop {
            if let Heard::Answer { id, outcome } = self.hear().await {
                assert_eq!(id, name);
                return serde_json::to_value(outcome).unwrap();
            }
        }
    }

    /// What is known now. There is nothing before the first message.
    pub fn state(&self) -> &State {
        self.state.as_ref().expect("no state yet")
    }

    pub async fn until(&mut self, what: &str, is_so: impl Fn(&State) -> bool) -> &State {
        let wait = async {
            while !self.state.as_ref().is_some_and(&is_so) {
                self.hear().await;
            }
        };
        let is_in_time = timeout(SOON, wait).await.is_ok();
        assert!(is_in_time, "{what}: {:#?}", self.state);
        self.state()
    }

    async fn hear(&mut self) -> Heard<State, st_api::ErrorCode, st_api::Warning> {
        let message = timeout(SOON, self.socket.next()).await.expect("nothing came");
        let Message::Text(text) = message.expect("the server hung up").unwrap() else {
            return Heard::Nothing;
        };
        let heard = self.follower.hear(&text).expect(&text);
        if let Heard::State(state) = &heard {
            self.state = Some(State::clone(state));
        }
        heard
    }
}
