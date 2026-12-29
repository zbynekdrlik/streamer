//! Writes a recording into files, out of the packets that the engine makes ([`st_beside::reel`]). It is a process of its
//! own, so a full disk or a fault in here does not touch the broadcast.

mod coming;
mod file;
mod run;
mod space;
mod writer;

pub use run::run;
pub use space::Disk;
pub use writer::Writer;

/// Why nothing is written.
#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("only {0} bytes are left on the disk")]
    Full(u64),
    #[error(transparent)]
    Disk(#[from] std::io::Error),
    #[error(transparent)]
    File(#[from] recording_file::Error),
}
