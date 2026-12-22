//! The value types pages and concepts share: what the replica keeps and
//! what its rules decide over, one per file. Plain values and the rules on
//! their own fields; no storage and no I/O.

mod attached_file;
mod attached_image;
mod attachment_refusal;
mod blob_policy;
mod blob_record;
mod blob_status;
mod composer_mode;
mod draft;
mod outbox_entry;
mod outbox_file;
mod outbox_status;
mod pending_crop;
mod read_mark;
mod safety_rule;
mod server_address;
mod server_addresses;
mod server_facts;
mod settings;
mod snippet;
mod snippet_id;

pub use attached_file::AttachedFile;
pub use attached_image::AttachedImage;
pub use attachment_refusal::AttachmentRefusal;
pub use blob_policy::BlobPolicy;
pub use blob_record::BlobRecord;
pub use blob_status::BlobStatus;
pub use composer_mode::ComposerMode;
pub use draft::Draft;
pub use outbox_entry::OutboxEntry;
pub use outbox_file::OutboxFile;
pub use outbox_status::OutboxStatus;
pub use pending_crop::PendingCrop;
pub use read_mark::ReadMark;
pub use safety_rule::SafetyRule;
pub use server_address::{AddressError, DEFAULT_PORT, ServerAddress};
pub use server_addresses::ServerAddresses;
pub use server_facts::ServerFacts;
pub use settings::Settings;
pub use snippet::Snippet;
pub use snippet_id::SnippetId;
