use std::collections::VecDeque;
use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::io;
use std::num::NonZeroU16;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::str::FromStr;

use rml_rtmp::chunk_io::ChunkDeserializer;
use rml_rtmp::handshake::{Handshake, HandshakeProcessResult, PeerType};
use rml_rtmp::messages::RtmpMessage;
use rml_rtmp::sessions::{
    ClientSession, ClientSessionConfig, ClientSessionError, ClientSessionEvent, ClientSessionResult,
    PublishRequestType,
};
use rml_rtmp::time::RtmpTimestamp;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::info;

use crate::{Connection, Kind, Tag, Target};

/// What a server says on its way to a yes. Every other word of this kind is a no.
const ON_THE_WAY: [&str; 3] =
    ["NetStream.Play.Reset", "NetStream.Play.PublishNotify", "NetStream.Data.Start"];

/// Why there is no connection, or not any more.
pub type Trouble = Box<dyn Error + Send + Sync>;

/// restreamer's intake, over RTMP.
#[derive(Clone, Debug)]
pub struct Restreamer {
    /// With the port.
    address: String,
    app: String,
    key: String,
}

impl Restreamer {
    /// With the port. The rest of where it goes is nobody's business.
    pub fn address(&self) -> &str {
        &self.address
    }
}

/// As it is written. It is not for a log: the key is in it.
impl Display for Restreamer {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let Self { address, app, key } = self;
        write!(f, "rtmp://{address}/{app}/{key}")
    }
}

/// From `rtmp://ADDRESS:PORT/APP/KEY`.
impl FromStr for Restreamer {
    type Err = &'static str;

    fn from_str(url: &str) -> Result<Self, Self::Err> {
        let parts = url.strip_prefix("rtmp://").map(|rest| rest.split('/').collect::<Vec<_>>());
        match parts.as_deref() {
            Some([address, app, key]) if is_whole(address) && !app.is_empty() && !key.is_empty() => {
                let [address, app, key] = [address, app, key].map(|part| (*part).to_owned());
                Ok(Self { address, app, key })
            }
            _ => Err("it is not rtmp://ADDRESS:PORT/APP/KEY"),
        }
    }
}

fn is_whole(address: &str) -> bool {
    let parts = address.split_once(':');
    parts.is_some_and(|(host, port)| !host.is_empty() && port.parse::<NonZeroU16>().is_ok())
}

impl Target for Restreamer {
    type Connection = Publishing;
    type Error = Trouble;

    async fn connect(&self) -> Result<Publishing, Trouble> {
        let mut line = Line::to(self, None).await?;
        let request = line.session.request_publishing(self.key.clone(), PublishRequestType::Live);
        line.ask(request, ClientSessionEvent::PublishRequestAccepted).await?;
        Ok(Publishing(line))
    }
}

impl Restreamer {
    /// Gives the broadcast back as restreamer took it in, from its last key picture on.
    pub async fn play(&self) -> Result<Playing, Trouble> {
        let mut line = Line::to(self, Some(Broadcast::default())).await?;
        let request = line.session.request_playback(self.key.clone());
        line.ask(request, ClientSessionEvent::PlaybackRequestAccepted).await?;
        Ok(Playing(line))
    }
}

async fn dial(address: &str) -> io::Result<TcpStream> {
    let stream = TcpStream::connect(address).await?;
    // Each tag goes out at once, also a small one.
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// The library breaks down at some of what a server may say, such as a message inside of another. After that only the
/// connection is of no use.
fn read<T, E: Into<Trouble>>(read: impl FnOnce() -> Result<T, E>) -> Result<T, Trouble> {
    let read = catch_unwind(AssertUnwindSafe(read));
    read.map_err(|_| "nobody can read what restreamer says")?.map_err(Into::into)
}

/// What the server said beyond its part of it is given back.
async fn shake_hands(stream: &mut TcpStream) -> Result<Vec<u8>, Trouble> {
    let mut hands = Handshake::new(PeerType::Client);
    stream.write_all(&hands.generate_outbound_p0_and_p1()?).await?;
    let mut heard = [0; 4096];
    loop {
        let count = stream.read(&mut heard).await?;
        let said = some(&heard[..count])?;
        match read(|| hands.process_bytes(said))? {
            HandshakeProcessResult::InProgress { response_bytes } => {
                stream.write_all(&response_bytes).await?
            }
            HandshakeProcessResult::Completed { response_bytes, remaining_bytes } => {
                stream.write_all(&response_bytes).await?;
                return Ok(remaining_bytes);
            }
        }
    }
}

/// Nothing at all is what one hears of a connection that is closed.
fn some(heard: &[u8]) -> Result<&[u8], Trouble> {
    if heard.is_empty() { Err("it was closed".into()) } else { Ok(heard) }
}

/// A connection, whichever way the broadcast goes over it.
struct Line {
    stream: TcpStream,
    session: ClientSession,
    /// Only where one comes back. It reads all that the session reads, and nothing that it alone does not understand may
    /// end a broadcast that goes out.
    broadcast: Option<Broadcast>,
}

/// The pictures and the sound that came and that nobody has asked for yet. The library's session leaves out what comes
/// under another number than the one on which the two agreed, and restreamer sends all of it under 0.
struct Broadcast {
    reader: ChunkDeserializer,
    came: VecDeque<Tag>,
}

impl Default for Broadcast {
    fn default() -> Self {
        Self { reader: ChunkDeserializer::new(), came: VecDeque::new() }
    }
}

impl Broadcast {
    fn take(&mut self, heard: &[u8]) -> Result<(), Trouble> {
        let mut rest = heard;
        while let Some(message) = self.reader.get_next_message(std::mem::take(&mut rest))? {
            let (kind, body) = match message.to_rtmp_message()? {
                RtmpMessage::VideoData { data } => (Kind::Picture, data),
                RtmpMessage::AudioData { data } => (Kind::Sound, data),
                RtmpMessage::SetChunkSize { size } => {
                    self.reader.set_max_chunk_size(size as usize)?;
                    continue;
                }
                _ => continue,
            };
            self.came.push_back(Tag { kind, ms: message.timestamp.value, body: body.into() });
        }
        Ok(())
    }
}

impl Line {
    async fn to(restreamer: &Restreamer, broadcast: Option<Broadcast>) -> Result<Self, Trouble> {
        let mut stream = dial(&restreamer.address).await?;
        let early = shake_hands(&mut stream).await?;
        let (session, _) = ClientSession::new(ClientSessionConfig::new())?;
        let mut it = Self { stream, session, broadcast };
        it.answer(&early).await?;
        let request = it.session.request_connection(restreamer.app.clone());
        it.ask(request, ClientSessionEvent::ConnectionRequestAccepted).await?;
        Ok(it)
    }

    /// Asks for something and waits until the server says yes.
    async fn ask(
        &mut self,
        request: Result<ClientSessionResult, ClientSessionError>,
        yes: ClientSessionEvent,
    ) -> Result<(), Trouble> {
        self.say(request?).await?;
        let mut heard = [0; 4096];
        loop {
            let count = self.stream.read(&mut heard).await?;
            for said in self.answer(some(&heard[..count])?).await? {
                match said {
                    said if said == yes => return Ok(()),
                    ClientSessionEvent::UnhandleableOnStatusCode { code }
                        if ON_THE_WAY.contains(&code.as_str()) => {}
                    ClientSessionEvent::ConnectionRequestRejected { description: why }
                    | ClientSessionEvent::UnhandleableOnStatusCode { code: why } => {
                        return Err(format!("restreamer refuses it: {why}").into());
                    }
                    other => info!("restreamer says {other:?}"),
                }
            }
        }
    }

    /// Hears what the server says, and answers what wants an answer. Gives what it means.
    async fn answer(&mut self, heard: &[u8]) -> Result<Vec<ClientSessionEvent>, Trouble> {
        let mut events = Vec::new();
        if let Some(broadcast) = &mut self.broadcast {
            read(|| broadcast.take(heard))?;
        }
        for result in read(|| self.session.handle_input(heard))? {
            match result {
                ClientSessionResult::RaisedEvent(
                    ClientSessionEvent::VideoDataReceived { .. }
                    | ClientSessionEvent::AudioDataReceived { .. },
                ) => {}
                ClientSessionResult::RaisedEvent(event) => events.push(event),
                other => self.say(other).await?,
            }
        }
        Ok(events)
    }

    async fn say(&mut self, what: ClientSessionResult) -> Result<(), Trouble> {
        if let ClientSessionResult::OutboundResponse(packet) = what {
            self.stream.write_all(&packet.bytes).await?;
        }
        Ok(())
    }
}

/// A connection over which a broadcast goes.
pub struct Publishing(Line);

impl Connection for Publishing {
    type Error = Trouble;

    async fn send(&mut self, tag: &Tag) -> Result<(), Trouble> {
        // It says little, and nobody else listens. An error is one that sending has as well, or there is nothing now.
        let Self(line) = self;
        let mut heard = [0; 4096];
        while let Ok(count) = line.stream.try_read(&mut heard) {
            line.answer(some(&heard[..count])?).await?;
        }
        let (body, time) = (tag.body.clone().into(), RtmpTimestamp::new(tag.ms));
        let packet = match tag.kind {
            Kind::Picture => line.session.publish_video_data(body, time, false),
            Kind::Sound => line.session.publish_audio_data(body, time, false),
        };
        line.say(packet?).await
    }
}

/// A connection over which a broadcast comes back.
pub struct Playing(Line);

impl Playing {
    /// The next picture or piece of the sound, in the order in which restreamer got them. It is not to be broken off.
    pub async fn next(&mut self) -> Result<Tag, Trouble> {
        let Self(line) = self;
        // A key picture in 4K has some 400 KB.
        let mut heard = vec![0; 1 << 16];
        loop {
            if let Some(tag) = line.broadcast.as_mut().and_then(|it| it.came.pop_front()) {
                return Ok(tag);
            }
            let count = line.stream.read(&mut heard).await?;
            line.answer(some(&heard[..count])?).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    /// With the wait for more a piece of sound would come up to 40 ms late.
    #[tokio::test]
    async fn it_does_not_wait_for_more_to_send() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stream = dial(&listener.local_addr().unwrap().to_string()).await.unwrap();
        assert!(stream.nodelay().unwrap());
    }
}
