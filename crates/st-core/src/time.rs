/// The time of a call: twice, because the clock of a computer can be set back in the middle of a service.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Now {
    /// ms since 1970, for what clients see.
    pub wall_ms: u64,
    /// ms that never go back, from any beginning. Every wait is measured with them.
    pub run_ms: u64,
}
