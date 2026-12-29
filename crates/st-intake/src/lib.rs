//! restreamer's own intake, the one that takes the broadcast on a stream computer. The tests here send to it as
//! streamer does and read the files that restreamer would send on.

use std::fs;
use std::sync::Arc;
use std::time::Duration;

use rs_core::models::InpointState;
use rs_inpoint::flv_chunker::{ChunkInfo, FlvChunkSink};
use rs_inpoint::rtmp_server::RtmpServer;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::sync::broadcast::Receiver;
use tokio::task::JoinHandle;
use tokio::time::timeout;

pub struct Intake {
    url: String,
    files: Receiver<ChunkInfo>,
    server: JoinHandle<()>,
    _folder: TempDir,
}

/// What restreamer has of a picture or of a piece of the sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub is_picture: bool,
    pub ms: u32,
    pub body: Vec<u8>,
}

impl Intake {
    /// It makes a new file when a connection ends, and when one holds as much as this.
    pub async fn start(file: Duration) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let sink = Arc::new(FlvChunkSink::new(folder.path().to_path_buf(), file));
        let files = sink.subscribe();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = RtmpServer::new("127.0.0.1", address.port());
        let server = tokio::spawn(async move {
            server.run_on_listener(listener, sink, InpointState::new()).await.unwrap();
        });
        Self { url: format!("rtmp://{address}/live/stream-test"), files, server, _folder: folder }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// What is in the next file.
    pub async fn file(&mut self) -> Vec<Tag> {
        let file =
            timeout(Duration::from_secs(20), self.files.recv()).await.expect("there is no file").unwrap();
        tags(&fs::read(file.path).unwrap())
    }
}

impl Drop for Intake {
    fn drop(&mut self) {
        self.server.abort();
    }
}

/// The tags of an FLV file: 13 bytes, and then each one between a head of 11 bytes and its length.
fn tags(mut flv: &[u8]) -> Vec<Tag> {
    let mut tags = Vec::new();
    flv = &flv[13..];
    while let Some((head, rest)) = flv.split_first_chunk::<11>() {
        let length = u32::from_be_bytes([0, head[1], head[2], head[3]]) as usize;
        let ms = u32::from_be_bytes([head[7], head[4], head[5], head[6]]);
        if matches!(head[0], 8 | 9) {
            tags.push(Tag { is_picture: head[0] == 9, ms, body: rest[..length].to_vec() });
        }
        flv = &rest[length + 4..];
    }
    tags
}
