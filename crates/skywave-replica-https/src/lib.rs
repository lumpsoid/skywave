//! The HTTPS connection to a server: the adapter behind the replica's
//! [`Connector`](skywave_replica::Connector) and
//! [`Transport`](skywave_replica::Transport) (D72). Only a head's
//! composition root and tests name it.
//!
//! - [`HttpsConnector`]: what a head opens the core with.
//! - [`HttpsTransport`]: the v1 API over mTLS, for a paired device.
//! - [`pair`]: the pairing client.

#![cfg_attr(not(test), warn(clippy::disallowed_methods))]

mod connector;
mod encoding;
mod pairing;
mod tls;
mod transport;

pub use connector::HttpsConnector;
pub use pairing::pair;
pub use transport::{HttpsTransport, TransportConfig};
