//! The page under its public name: a browser plays the live picture and the sound only on `https://`, or on the computer
//! itself. The certificate and the listener are `wstack-https`; here is what the status says of them.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use wstack_https::{Https, Store};

const DAY: u64 = 24 * 60 * 60;

/// Where the page is served, and what that takes.
pub struct Site {
    pub name: String,
    pub address: SocketAddr,
    /// The file with the token of Cloudflare, which proves to Let's Encrypt that the name is ours.
    pub token: PathBuf,
    /// The folder for the certificate.
    pub certificate: PathBuf,
}

/// How it stands with the page there. The status takes it from the request ([`axum::Extension`]).
#[derive(Clone, Default)]
pub struct Secure(Arc<Mutex<Https>>);

impl Secure {
    pub(crate) fn now(&self) -> Https {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Serves `router` at the site until it is dropped, and tries again after each failure.
    pub async fn serve(self, site: Site, router: Router) -> Infallible {
        let no_token = no_token(&site.token);
        let store = Store::new(&site.certificate).token_in(&site.token);
        let site =
            wstack_https::Site { name: site.name, address: site.address, app: "streamer".into(), no_token };
        let tell = move |https| *self.0.lock().unwrap_or_else(PoisonError::into_inner) = https;
        wstack_https::serve(site, store, router, tell).await
    }
}

fn no_token(file: &Path) -> String {
    format!("v súbore {} nie je kľúč ku Cloudflare", file.display())
}

/// What a person should know of it. `now` is in seconds since 1970.
pub(crate) fn trouble(https: &Https, now: u64) -> Option<String> {
    let (name, why) = (&https.name, https.error.as_ref()?);
    Some(match https.until.unwrap_or(0).saturating_sub(now) {
        0 => format!("Stránka sa na adrese https://{name} neotvorí: {why}"),
        // Another program has the port, or the next certificate does not come. The first attempt is a month before.
        left => {
            let days = left / DAY;
            format!("Adresa https://{name} nie je v poriadku (certifikát platí ešte dní: {days}): {why}")
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_hears_what_is_wrong_and_how_much_time_there_is() {
        const NOW: u64 = 1_800_000_000;
        let trouble = |until, error: Option<&str>| {
            let error = error.map(Into::into);
            trouble(&Https { name: "page.example.org".into(), until, error }, NOW)
        };
        assert_eq!(trouble(None, None), None, "the first one is on its way");
        assert_eq!(trouble(Some(NOW + DAY), None), None);
        let closed = "Stránka sa na adrese https://page.example.org neotvorí: no".to_owned();
        for until in [None, Some(NOW), Some(NOW - 1)] {
            assert_eq!(trouble(until, Some("no")).as_ref(), Some(&closed), "{until:?}");
        }
        for (left, days) in [(1, 0), (30 * DAY - 1, 29), (30 * DAY, 30)] {
            let until = format!("(certifikát platí ešte dní: {days}): no");
            let trouble = trouble(Some(NOW + left), Some("no")).unwrap();
            assert!(trouble.ends_with(&until), "{trouble}");
        }
    }
}
