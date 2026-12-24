//! Stands in for the network in this crate's tests, beside the replica's
//! fakes ([`LinkOnly`], [`Offline`](skywave_replica::Offline)).

use std::sync::Arc;

use skywave_replica::identity::Identity;
use skywave_replica::model::ServerAddress;
use skywave_replica::pairing::{PairError, Paired};
use skywave_replica::transport::{Connector, ExpectedRun, Transport, TransportError};
use skywave_replica::{LinkEndpoints, LinkOnly};

type Connect<T> = Box<dyn Fn() -> Result<Arc<T>, TransportError> + Send + Sync>;

/// A [`Connector`] whose transports a test makes. It never pairs.
pub(crate) struct FakeConnector<T>(Connect<T>);

impl<T: Transport + 'static> FakeConnector<T> {
    /// Every connect is answered by `connect`.
    pub(crate) fn answering(
        connect: impl Fn() -> Result<Arc<T>, TransportError> + Send + Sync + 'static,
    ) -> FakeConnector<T> {
        FakeConnector(Box::new(connect))
    }

    /// Every connect reaches `server`.
    pub(crate) fn to(server: Arc<T>) -> FakeConnector<T> {
        FakeConnector::answering(move || Ok(server.clone()))
    }
}

impl<S: LinkEndpoints + 'static> FakeConnector<LinkOnly<Arc<S>>> {
    /// Every connect reaches `server`, which serves only the link's
    /// endpoints. The test keeps its own `Arc` to look at it.
    pub(crate) fn link(server: Arc<S>) -> FakeConnector<LinkOnly<Arc<S>>> {
        FakeConnector::to(Arc::new(LinkOnly(server)))
    }
}

impl<T: Transport + 'static> Connector for FakeConnector<T> {
    type Transport = T;

    fn connect(
        &self,
        _: &ServerAddress,
        _: &dyn Identity,
        _: &ExpectedRun,
    ) -> Result<Arc<T>, TransportError> {
        (self.0)()
    }

    async fn pair(
        &self,
        _: &ServerAddress,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<Paired, PairError> {
        Err(PairError::Unreachable("no network".into()))
    }
}
