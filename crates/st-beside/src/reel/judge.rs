use std::convert::Infallible;
use std::future::pending;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep_until};
use tracing::warn;

/// So long nobody has to write. `streamer-out` is there much sooner, also after a new start.
const PATIENCE: Duration = Duration::from_secs(5);

pub(super) enum News {
    /// The name of the file into which this recording is written, or none when it cannot be written.
    Said(u64, Option<String>),
    /// The one that was there ended by itself, or was let go.
    Gone,
    /// It was waited for long enough.
    Late,
}

/// How it stands with the recording that is wanted.
enum Stand {
    /// No file is written yet, or none any more.
    Waits {
        until: Instant,
    },
    Written {
        since: Instant,
    },
    Fails,
}

/// Tells of each recording that is wanted which file is written, and none when it is not written.
///
/// A new `streamer-out` does not get more time than the one before it, else one that ends again and again would never be
/// told.
pub(super) async fn judge(
    mut wanted: watch::Receiver<Option<u64>>,
    mut news: mpsc::Receiver<News>,
    mut tell: impl FnMut(u64, Option<String>),
) -> Infallible {
    let mut run = None;
    let mut stand = Stand::Fails;
    loop {
        let wants = *wanted.borrow_and_update();
        if std::mem::replace(&mut run, wants) != wants {
            stand = Stand::Waits { until: Instant::now() + PATIENCE };
        }
        let late = async {
            match stand {
                Stand::Waits { until } => sleep_until(until).await,
                Stand::Written { .. } | Stand::Fails => pending().await,
            }
        };
        let news = tokio::select! {
            biased;
            Ok(()) = wanted.changed() => continue,
            Some(news) = news.recv() => news,
            () = late => News::Late,
        };
        let now = Instant::now();
        let file = match (news, &stand) {
            // It is about an earlier one.
            (News::Said(about, _), _) if Some(about) != run => continue,
            (News::Said(_, file), _) => file,
            (News::Gone, Stand::Waits { .. } | Stand::Fails) => continue,
            (News::Gone, Stand::Written { since }) if now - *since >= PATIENCE => {
                stand = Stand::Waits { until: now + PATIENCE };
                continue;
            }
            // Of one that ends so soon there are only pieces.
            (News::Gone | News::Late, _) => None,
        };
        stand = match (&file, stand) {
            (Some(_), Stand::Written { since }) => Stand::Written { since },
            (Some(_), _) => Stand::Written { since: now },
            (None, _) => Stand::Fails,
        };
        let Some(run) = run else { continue };
        if file.is_none() {
            warn!("recording {run} is not written");
        }
        tell(run, file);
    }
}
