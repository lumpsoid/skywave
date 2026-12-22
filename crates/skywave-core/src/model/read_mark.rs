use skywave_proto::Seq;

/// How far this device has read a session: through `seq`, when the session
/// had `notable` notable events (D5: per device, never synced).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadMark {
    pub seq: Seq,
    pub notable: u64,
}
