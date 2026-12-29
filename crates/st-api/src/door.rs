//! What wstack's door has to know of streamer.

use wstack_state::{Api, Code, Never};

use crate::{Ask, Command, ErrorCode, State, Warning};

/// streamer's API, for the names below. It has no values.
pub enum StreamerApi {}

impl Api for StreamerApi {
    const NAME: &'static str = "streamer";
    type State = State;
    type Command = Command;
    type Warning = Warning;
    type Code = ErrorCode;
    type Told = Never;
    type Ask = Ask;
}

pub type Outcome = wstack_state::Outcome<ErrorCode, Warning>;
pub type Failed = wstack_state::Failed<ErrorCode>;

impl wstack_state::State for State {
    fn rev(&self) -> u64 {
        self.rev
    }
}

impl Code for ErrorCode {
    const BAD_REQUEST: Self = Self::BadRequest;
    const NOT_SUPPORTED: Self = Self::NotSupported;
    const UNAVAILABLE: Self = Self::Unavailable;

    fn status(self) -> u16 {
        match self {
            Self::BadRequest => 400,
            Self::PeopleOnly | Self::ForeignPage => 403,
            Self::UnknownSource | Self::NotFound => 404,
            Self::InService | Self::TransitionActive => 409,
            Self::NotSupported => 501,
            Self::Unavailable => 503,
            Self::Unknown => 500,
        }
    }
}
