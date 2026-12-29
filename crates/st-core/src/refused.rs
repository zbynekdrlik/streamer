use st_api::{ErrorCode, MAX_FADE_MS, SourceId};

/// Why a command was not done. The text is for a person who reads a log.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("there is no such source")]
    UnknownSource,
    #[error("the kind of the change is not cut or fade")]
    UnknownKind,
    #[error("a fade of {0} ms is longer than {MAX_FADE_MS} ms")]
    TooLong(u32),
    #[error("a fade is running; a cut ends it")]
    TransitionActive,
    #[error(
        "this client is a tool: it never touches PRO and changes nothing in a service; for tests there is TEST"
    )]
    PeopleOnly,
    #[error("TEST does not go out while {} is broadcast", .0.name())]
    InService(SourceId),
}

impl Refused {
    pub fn code(self) -> ErrorCode {
        match self {
            Self::UnknownSource => ErrorCode::UnknownSource,
            Self::UnknownKind | Self::TooLong(_) => ErrorCode::BadRequest,
            Self::TransitionActive => ErrorCode::TransitionActive,
            Self::PeopleOnly => ErrorCode::PeopleOnly,
            Self::InService(_) => ErrorCode::InService,
        }
    }
}
