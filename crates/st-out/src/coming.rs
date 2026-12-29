use std::cell::OnceCell;
use std::io;
use std::sync::mpsc::{Receiver, channel};
use std::thread;

use recording_file::{Begun, Target};
use tracing::info;

use crate::Error;

/// A file that a thread of its own begins, because the disk can stand just then.
pub struct Coming {
    pub start_ns: i64,
    /// Takes at once what is written.
    pub file: Begun,
    /// Its name.
    pub begins: Receiver<Result<String, Error>>,
}

impl Coming {
    /// `begin` gives the file and its name.
    pub fn new(
        start_ns: i64,
        begin: impl FnOnce() -> Result<(Begun, String), Error> + Send + 'static,
    ) -> io::Result<Self> {
        let ((tell, begins), (give, comes)) = (channel(), channel());
        // Nobody may be there any more who wants to know.
        thread::Builder::new().name("begin".into()).spawn(move || match begin() {
            Ok((file, name)) => {
                info!("{name} begins");
                let _ = give.send(file);
                let _ = tell.send(Ok(name));
            }
            Err(e) => drop(tell.send(Err(e))),
        })?;
        Ok(Self { start_ns, file: Box::new(Late { comes, file: OnceCell::new() }), begins })
    }
}

/// Waits for the file when there is something for it. That is in the thread which writes.
struct Late {
    comes: Receiver<Begun>,
    file: OnceCell<Begun>,
}

impl Late {
    fn file(&self) -> io::Result<&Begun> {
        if let Some(file) = self.file.get() {
            return Ok(file);
        }
        let file = self.comes.recv().map_err(|_| io::Error::other("the file did not begin"))?;
        Ok(self.file.get_or_init(|| file))
    }
}

impl Target for Late {
    fn put(&self, bytes: &[u8], at: u64) -> io::Result<()> {
        self.file()?.put(bytes, at)
    }

    fn make_sure(&self) -> io::Result<()> {
        self.file()?.make_sure()
    }
}
