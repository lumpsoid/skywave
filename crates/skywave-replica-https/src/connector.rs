//! [`HttpsConnector`]: the replica's [`Connector`] over HTTPS.

use std::sync::Arc;

use skywave_replica::{
    BoxFuture, Connector, ExpectedRun, Identity, PairError, Paired, ServerAddress, Transport,
    TransportError,
};

use crate::pairing::pair;
use crate::transport::{HttpsTransport, TransportConfig};

/// Reaches servers over HTTPS, each connection with the timeouts of one
/// [`TransportConfig`]; [`Default`] is what heads use.
#[derive(Debug, Clone, Default)]
pub struct HttpsConnector {
    config: TransportConfig,
}

impl HttpsConnector {
    pub fn new(config: TransportConfig) -> HttpsConnector {
        HttpsConnector { config }
    }
}

impl Connector for HttpsConnector {
    fn connect(
        &self,
        address: &ServerAddress,
        identity: &dyn Identity,
        run: &ExpectedRun,
    ) -> Result<Arc<dyn Transport>, TransportError> {
        let transport = HttpsTransport::new(address, identity, self.config.clone(), run.clone())?;
        Ok(Arc::new(transport))
    }

    fn pair<'a>(
        &'a self,
        address: &'a ServerAddress,
        code: &'a str,
        fingerprint: &'a str,
        device_name: &'a str,
    ) -> BoxFuture<'a, Result<Paired, PairError>> {
        Box::pin(pair(address, code, fingerprint, device_name, &self.config))
    }
}
