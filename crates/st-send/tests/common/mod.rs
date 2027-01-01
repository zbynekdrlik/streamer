//! An RTMP server that hears one connection. `st-engine` tries the whole program with it.
#![allow(dead_code)]

use std::collections::VecDeque;
use std::time::Duration;

use rml_rtmp::handshake::{Handshake, HandshakeProcessResult, PeerType};
use rml_rtmp::sessions::{
    ServerSession, ServerSessionConfig, ServerSessionEvent as Event, ServerSessionResult,
};
use rml_rtmp::time::RtmpTimestamp;
use st_send::{Kind, Tag};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;

const SOON: Duration = Duration::from_secs(20);

/// The other end of a connection.
pub struct Server {
    pub stream: TcpStream,
    pub session: ServerSession,
    /// What it heard and nobody has asked for yet.
    heard: VecDeque<Event>,
}

impl Server {
    /// The next one who comes, who gets what it wants when that is `live/stream-test`.
    pub async fn of(listener: &TcpListener) -> Self {
        let mut it = Self::greeted(listener).await;
        it.accept("live").await;
        it.accept("live/stream-test").await;
        it
    }

    /// The next one who comes, before it gets anything.
    pub async fn greeted(listener: &TcpListener) -> Self {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut hands = Handshake::new(PeerType::Server);
        stream.write_all(&hands.generate_outbound_p0_and_p1().unwrap()).await.unwrap();
        let mut heard = [0; 4096];
        let early = loop {
            let count = stream.read(&mut heard).await.unwrap();
            match hands.process_bytes(&heard[..count]).unwrap() {
                HandshakeProcessResult::InProgress { response_bytes } => {
                    stream.write_all(&response_bytes).await.unwrap();
                }
                HandshakeProcessResult::Completed { response_bytes, remaining_bytes } => {
                    // The end of the greeting and what the session begins with come in one piece.
                    let (session, first) = ServerSession::new(ServerSessionConfig::new()).unwrap();
                    let first = first.into_iter().filter_map(packet).flatten();
                    let piece: Vec<_> = response_bytes.into_iter().chain(first).collect();
                    stream.write_all(&piece).await.unwrap();
                    break (session, remaining_bytes);
                }
            }
        };
        let (session, early) = early;
        let mut it = Self { stream, session, heard: VecDeque::new() };
        it.take(&early).await;
        it
    }

    async fn take(&mut self, heard: &[u8]) {
        let results = self.session.handle_input(heard).unwrap();
        self.say(results).await;
    }

    async fn say(&mut self, results: Vec<ServerSessionResult>) {
        for result in results {
            match result {
                ServerSessionResult::RaisedEvent(event) => self.heard.push_back(event),
                other => self.stream.write_all(&packet(other).unwrap_or_default()).await.unwrap(),
            }
        }
    }

    /// The next event that is one of the wanted ones. There is none when the client is gone.
    pub async fn next<T>(&mut self, wanted: impl Fn(&Event) -> Option<T>) -> Option<T> {
        let mut heard = vec![0; 1 << 16];
        loop {
            while let Some(event) = self.heard.pop_front() {
                if let Some(found) = wanted(&event) {
                    return Some(found);
                }
            }
            let count =
                timeout(SOON, self.stream.read(&mut heard)).await.expect("nothing comes").unwrap_or(0);
            if count == 0 {
                return None;
            }
            self.take(&heard[..count]).await;
        }
    }

    /// The next picture or piece of sound.
    pub async fn tag(&mut self) -> Option<Tag> {
        let tag =
            |kind, time: &RtmpTimestamp, data: &[u8]| Some(Tag { kind, ms: time.value, body: data.into() });
        self.next(|event| match event {
            Event::VideoDataReceived { data, timestamp, .. } => tag(Kind::Picture, timestamp, data),
            Event::AudioDataReceived { data, timestamp, .. } => tag(Kind::Sound, timestamp, data),
            _ => None,
        })
        .await
    }

    pub async fn accept(&mut self, wanted: &str) {
        let number = self.asked(wanted).await;
        let results = self.session.accept_request(number).unwrap();
        self.say(results).await;
    }

    /// Gives something to one who plays. Its stream is the first one of the connection.
    pub async fn give(&mut self, tag: &Tag) {
        let (body, time) = (tag.body.clone().into(), RtmpTimestamp::new(tag.ms));
        let packet = match tag.kind {
            Kind::Picture => self.session.send_video_data(1, body, time, false),
            Kind::Sound => self.session.send_audio_data(1, body, time, false),
        };
        self.stream.write_all(&packet.unwrap().bytes).await.unwrap();
    }

    pub async fn refuse(&mut self, wanted: &str, why: &str) {
        let number = self.asked(wanted).await;
        let results = self.session.reject_request(number, "NetConnection.Connect.Rejected", why).unwrap();
        self.say(results).await;
    }

    /// Waits until this is asked for. Gives the number of the question.
    pub async fn asked(&mut self, wanted: &str) -> u32 {
        let asked = self.next(|event| match event {
            Event::ConnectionRequested { request_id, app_name } => Some((*request_id, app_name.clone())),
            Event::PublishStreamRequested { request_id, app_name, stream_key, .. } => {
                Some((*request_id, format!("{app_name}/{stream_key}")))
            }
            Event::PlayStreamRequested { request_id, app_name, stream_key, .. } => {
                Some((*request_id, format!("{app_name}/{stream_key} back")))
            }
            _ => None,
        });
        let (number, what) = asked.await.expect("it is gone");
        assert_eq!(what, wanted);
        number
    }
}

pub fn packet(result: ServerSessionResult) -> Option<Vec<u8>> {
    match result {
        ServerSessionResult::OutboundResponse(packet) => Some(packet.bytes),
        _ => None,
    }
}
