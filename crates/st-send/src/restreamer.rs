use std::error::Error;
use std::io;
use std::num::NonZeroU16;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::str::FromStr;

use rml_rtmp::handshake::{Handshake, HandshakeProcessResult, PeerType};
use rml_rtmp::sessions::{
    ClientSession, ClientSessionConfig, ClientSessionError, ClientSessionEvent, ClientSessionResult,
    PublishRequestType,
};
use rml_rtmp::time::RtmpTimestamp;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tracing::info;

use crate::{Connection, Kind, Tag, Target};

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
        let mut stream = dial(&self.address).await?;
        let early = shake_hands(&mut stream).await?;
        let (session, _) = ClientSession::new(ClientSessionConfig::new())?;
        let mut it = Publishing { stream, session };
        it.answer(&early).await?;
        let request = it.session.request_connection(self.app.clone());
        it.ask(request, ClientSessionEvent::ConnectionRequestAccepted).await?;
        let request = it.session.request_publishing(self.key.clone(), PublishRequestType::Live);
        it.ask(request, ClientSessionEvent::PublishRequestAccepted).await?;
        Ok(it)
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

/// A connection over which a broadcast goes.
pub struct Publishing {
    stream: TcpStream,
    session: ClientSession,
}

impl Publishing {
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
        for result in read(|| self.session.handle_input(heard))? {
            match result {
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

impl Connection for Publishing {
    type Error = Trouble;

    async fn send(&mut self, tag: &Tag) -> Result<(), Trouble> {
        // It says little, and nobody else listens. An error is one that sending has as well, or there is nothing now.
        let mut heard = [0; 4096];
        while let Ok(count) = self.stream.try_read(&mut heard) {
            self.answer(some(&heard[..count])?).await?;
        }
        let (body, time) = (tag.body.clone().into(), RtmpTimestamp::new(tag.ms));
        let packet = match tag.kind {
            Kind::Picture => self.session.publish_video_data(body, time, false),
            Kind::Sound => self.session.publish_audio_data(body, time, false),
        };
        self.say(packet?).await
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
