/// Whether blobs download alongside metadata or on explicit intent (D6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlobPolicy {
    Eager,
    #[default]
    OnDemand,
}
