//! What the tests of crates above this one do to a core that only its owner
//! may: play the engine or the owner, and look at the store behind the model.

use crate::client::{Core, lock};
use crate::seam::{OwnerRequest, Request, Seam};
use crate::store::Store;

impl Seam {
    /// The core this handle is to.
    pub fn core(&self) -> &Core {
        &self.core
    }

    /// The next request a detached core made, if one waits. The receiver
    /// stays for the next call, unlike with [`Seam::take_requests`].
    pub fn next_request(&self) -> Option<Request> {
        lock(&self.core.shared.request_rx)
            .as_ref()
            .and_then(|requests| requests.try_recv().ok())
    }

    /// The next owner request a detached core made, if one waits. The
    /// receiver stays for the next call, unlike with
    /// [`Seam::take_owner_requests`].
    pub fn next_owner_request(&self) -> Option<OwnerRequest> {
        lock(&self.core.shared.owner_rx)
            .as_ref()
            .and_then(|requests| requests.try_recv().ok())
    }

    /// Reads or changes the store past the model; [`Seam::resync`] shows it.
    pub fn with_store<R>(&self, access: impl FnOnce(&mut Store) -> R) -> R {
        access(&mut lock(&self.core.shared.state).store)
    }

    /// Reloads the model from the store, as opening the core does.
    pub fn resync(&self) {
        lock(&self.core.shared.state).resync();
    }
}
