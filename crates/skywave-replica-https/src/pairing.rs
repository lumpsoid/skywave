//! The pairing client (architecture.md "Pairing", D9).
//!
//! [`pair`] generates an ECDSA P-256 key and CSR, connects without a client
//! certificate and trusts the server only if it presents the CA with the
//! entered fingerprint (checked before the code is sent), then redeems the
//! code via `POST /v1/pair`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bytes::Bytes;
use hyper::{Method, StatusCode, header};
use rcgen::{CertificateParams, DistinguishedName, KeyPair};
use skywave_proto::{PairRequest, PairResponse, path};
use skywave_replica::identity::cert_fingerprint;
use skywave_replica::pairing::parse_fingerprint;
use skywave_replica::{
    PairError, Paired, PairedCredentials, ServerAddress, TransportError, normalize_code,
};

use crate::tls;
use crate::transport::{Http, TransportConfig};

/// Pairs with the server at `address` using the one-time `code`, trusting
/// it only if its CA has `fingerprint`. Inputs are normalised and checked
/// before anything touches the network. Nothing is stored:
/// that is [`Seam::pairing_succeeded`](skywave_replica::Seam::pairing_succeeded).
pub async fn pair(
    address: &ServerAddress,
    code: &str,
    fingerprint: &str,
    device_name: &str,
    config: &TransportConfig,
) -> Result<Paired, PairError> {
    let code = normalize_code(code)?;
    let expected = parse_fingerprint(fingerprint)?;

    let key = KeyPair::generate().map_err(|e| PairError::Key(e.to_string()))?;
    let mut params = CertificateParams::default();
    // The server replaces the subject with the device id.
    params.distinguished_name = DistinguishedName::new();
    let csr_pem = params
        .serialize_request(&key)
        .and_then(|csr| csr.pem())
        .map_err(|e| PairError::Key(e.to_string()))?;
    let body = serde_json::to_vec(&PairRequest {
        code,
        csr_pem,
        device_name: device_name.to_owned(),
    })
    .map_err(|e| PairError::Key(e.to_string()))?;

    let mismatch = Arc::new(AtomicBool::new(false));
    let http = Http::new(
        address.clone(),
        tls::pairing_config(expected, mismatch.clone()),
        config.clone(),
    );
    let reply = http
        .request(
            Method::POST,
            path::PAIR,
            &[],
            Bytes::from(body),
            config.request_timeout,
        )
        .await
        .map_err(|e| match e {
            _ if mismatch.load(Ordering::SeqCst) => PairError::FingerprintMismatch,
            TransportError::Tls(reason)
            | TransportError::UntrustedServer(reason)
            | TransportError::ServerNameMismatch(reason) => PairError::BadServerCertificate(reason),
            TransportError::Timeout => PairError::Unreachable("timed out".into()),
            other => PairError::Unreachable(other.to_string()),
        })?;
    match reply.status {
        StatusCode::OK => {}
        StatusCode::BAD_REQUEST => return Err(PairError::BadRequest),
        StatusCode::UNAUTHORIZED => return Err(PairError::CodeRejected),
        StatusCode::TOO_MANY_REQUESTS => {
            let retry_after_secs = reply
                .headers
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse().ok());
            return Err(PairError::RateLimited { retry_after_secs });
        }
        other => return Err(PairError::BadStatus(other.as_u16())),
    }
    let resp: PairResponse = reply.json().map_err(|e| PairError::Decode(e.to_string()))?;
    let ca = cert_fingerprint(&resp.ca_cert_pem)
        .ok_or_else(|| PairError::Decode("ca_cert_pem holds no certificate".into()))?;
    if ca != expected {
        return Err(PairError::CaMismatch);
    }
    if cert_fingerprint(&resp.device_cert_pem).is_none() {
        return Err(PairError::Decode(
            "device_cert_pem holds no certificate".into(),
        ));
    }
    Ok(Paired {
        address: address.clone(),
        credentials: PairedCredentials {
            device_id: resp.device_id,
            device_key_pem: key.serialize_pem(),
            device_cert_pem: resp.device_cert_pem,
            ca_cert_pem: resp.ca_cert_pem,
        },
    })
}
