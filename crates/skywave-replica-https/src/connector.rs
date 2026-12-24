//! [`HttpsConnector`]: the replica's [`Connector`] over HTTPS.

use std::sync::Arc;

use skywave_replica::{
    Connector, ExpectedRun, Identity, PairError, Paired, ServerAddress, TransportError,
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
    type Transport = HttpsTransport;

    fn connect(
        &self,
        address: &ServerAddress,
        identity: &dyn Identity,
        run: &ExpectedRun,
    ) -> Result<Arc<HttpsTransport>, TransportError> {
        let transport = HttpsTransport::new(address, identity, self.config.clone(), run.clone())?;
        Ok(Arc::new(transport))
    }

    async fn pair(
        &self,
        address: &ServerAddress,
        code: &str,
        fingerprint: &str,
        device_name: &str,
    ) -> Result<Paired, PairError> {
        pair(address, code, fingerprint, device_name, &self.config).await
    }
}
