//! How it goes with the broadcast in the network, which `streamer-ndi` says to whoever wants to know it.

use tokio::sync::broadcast;

use crate::{Live, Said};

/// Only the newest counts.
const WAIT: usize = 1;

/// It is said again and again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goes {
    /// The name in the network, with that of the computer.
    pub name: String,
    /// How many take it.
    pub receivers: u32,
    /// Why nothing goes out, or only black.
    pub trouble: Option<String>,
}

const WELL: u8 = 1;
const LOST: u8 = 2;

impl Said for Goes {
    fn to_bytes(&self) -> Vec<u8> {
        let (kind, trouble) = match &self.trouble {
            None => (WELL, ""),
            Some(trouble) => (LOST, trouble.as_str()),
        };
        let name = self.name.as_bytes();
        let length = (name.len() as u32).to_be_bytes();
        [&[kind], &self.receivers.to_be_bytes()[..], &length, name, trouble.as_bytes()].concat()
    }

    fn from_bytes(kind: u8, rest: &[u8]) -> Option<Self> {
        let (receivers, rest) = rest.split_first_chunk()?;
        let (length, rest) = rest.split_first_chunk()?;
        let (name, trouble) = rest.split_at_checked(u32::from_be_bytes(*length) as usize)?;
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).ok();
        let trouble = match kind {
            WELL if trouble.is_empty() => None,
            LOST => Some(text(trouble)?),
            _ => return None,
        };
        Some(Self { name: text(name)?, receivers: u32::from_be_bytes(*receivers), trouble })
    }
}

/// Where `streamer-ndi` puts it.
pub fn news() -> Live<Goes> {
    broadcast::channel(WAIT).0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(bytes: &[u8]) -> Option<Goes> {
        Goes::from_bytes(bytes[0], &bytes[1..])
    }

    #[test]
    fn it_is_heard_as_it_was_said() {
        for trouble in [None, Some(String::new()), Some("no nstack: žiadna".into())] {
            for (name, receivers) in [("STREAM-SNV (stream)", 3), ("Ž", u32::MAX), ("", 0)] {
                let goes = Goes { name: name.into(), receivers, trouble: trouble.clone() };
                assert_eq!(heard(&goes.to_bytes()), Some(goes));
            }
        }
    }

    #[test]
    fn what_is_no_news_is_refused() {
        let whole = Goes { name: "AB".into(), receivers: 1, trouble: None }.to_bytes();
        for length in 1..whole.len() {
            assert_eq!(heard(&whole[..length]), None, "{length} bytes");
        }
        assert_eq!(heard(&[&whole[..], b"more"].concat()), None, "it has no trouble");
        assert_eq!(heard(&[&[3], &whole[1..]].concat()), None);
        assert_eq!(heard(&[&whole[..whole.len() - 1], &[0xff]].concat()), None);
    }
}
