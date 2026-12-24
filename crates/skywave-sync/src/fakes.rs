//! Stands in for the network in this crate's tests.

use std::sync::Arc;

use skywave_replica::identity::Identity;
use skywave_replica::model::ServerAddress;
use skywave_replica::pairing::{PairError, Paired};
use skywave_replica::transport::{BoxFuture, Connector, ExpectedRun, Transport, TransportError};

use crate::sync::EngineConfig;

/// A [`Connector`] whose transports a test makes. It never pairs.
pub(crate) struct FakeConnector<F>(F);

impl FakeConnector<()> {
    /// Every connect is answered by `connect`.
    pub(crate) fn answering<F>(connect: F) -> Arc<dyn Connector>
    where
        F: Fn() -> Result<Arc<dyn Transport>, TransportError> + Send + Sync + 'static,
    {
        Arc::new(FakeConnector(connect))
    }

    /// Every connect reaches `server`.
    pub(crate) fn to(server: Arc<impl Transport + 'static>) -> Arc<dyn Connector> {
        FakeConnector::answering(move || Ok(server.clone()))
    }
}

/// No server to reach.
pub(crate) struct Offline;

impl Connector for Offline {
    fn connect(
        &self,
        _: &ServerAddress,
        _: &dyn Identity,
        _: &ExpectedRun,
    ) -> Result<Arc<dyn Transport>, TransportError> {
        Err(TransportError::Unreachable("no network".into()))
    }

    fn pair<'a>(
        &'a self,
        _: &'a ServerAddress,
        _: &'a str,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Paired, PairError>> {
        Box::pin(async { Err(PairError::Unreachable("no network".into())) })
    }
}

impl<F> Connector for FakeConnector<F>
where
    F: Fn() -> Result<Arc<dyn Transport>, TransportError> + Send + Sync,
{
    fn connect(
        &self,
        _: &ServerAddress,
        _: &dyn Identity,
        _: &ExpectedRun,
    ) -> Result<Arc<dyn Transport>, TransportError> {
        (self.0)()
    }

    fn pair<'a>(
        &'a self,
        address: &'a ServerAddress,
        code: &'a str,
        fingerprint: &'a str,
        device_name: &'a str,
    ) -> BoxFuture<'a, Result<Paired, PairError>> {
        Offline.pair(address, code, fingerprint, device_name)
    }
}

/// An engine with no server to reach.
impl Default for EngineConfig {
    fn default() -> Self {
        EngineConfig::new(Offline)
    }
}
