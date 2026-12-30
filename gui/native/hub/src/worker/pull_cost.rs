//! What a pull and a TLS handshake cost the device's CPU, off the worker
//! (perf-16). A probe, not a check: it prints and asserts nothing about time.
//!
//! ```sh
//! cargo test --release -p hub --lib pull_cost:: -- --ignored --nocapture
//! ```
//!
//! While behind, the sync engine pulls 500 events, hands them to the worker
//! and waits until they are stored before the next pull, so what a pull costs
//! here adds to what storing it costs there ([`catch_up_cost`]). This drives
//! the real [`HttpsTransport`](skywave_replica_https::HttpsTransport) against
//! a server on this device's loopback, which has the frames ready, with TLS
//! set up as skywaved's:
//!
//! - [`handshakes`]: a request on a connection of its own, by a transport that
//!   never met the server (as after a reconnect) and by one that resumes its
//!   session, beside one on a connection already open.
//! - [`pulls`]: a whole pull on an open connection, and its two large parts
//!   alone: the zstd frame decoded, the JSON parsed.
//!
//! `wall` holds the server's work too, `cpu` only this thread's, which is the
//! client's but for the frame's decoding (on a blocking thread).
//!
//! The batches are the catch-up probe's, which repeat themselves more than
//! real ones, so they compress better. `PULLS=<dir>` takes each file there as
//! one JSON [`EventBatch`] instead.
//!
//! [`catch_up_cost`]: super::catch_up_cost

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::Full;
use hyper::header::{CONTENT_ENCODING, HeaderValue};
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;
use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, KeyUsagePurpose};
use rustix::time::{ClockId, clock_gettime};
use rustls::RootCertStore;
use rustls::server::WebPkiClientVerifier;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use skywave_proto::{EventBatch, EventsQuery};
use skywave_replica::{Connector, DeviceId, DeviceKey, ExpectedRun, Identity, Seq, Transport};
use skywave_replica_https::{HttpsConnector, TransportConfig};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use super::blob_progress_cost::figures;
use super::catch_up_cost::Server as Log;

/// Requests timed per kind, after [`WARM_UP`] that are not.
const REQUESTS: usize = 40;
const WARM_UP: usize = 3;
/// Pulls taken from the log, past the first ones, which create sessions.
const PULLS: usize = 20;
const SKIPPED: usize = 20;
/// skywaved's compression level.
const LEVEL: i32 = 3;

#[test]
#[ignore = "timing, not a check: run by hand"]
fn pull_cost() {
    let pulls = json_pulls();
    let frames: Vec<Bytes> = pulls
        .iter()
        .map(|json| zstd::bulk::compress(json, LEVEL).unwrap().into())
        .collect();
    let pki = Pki::new();
    let address = serve(&pki, frames.clone());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        handshakes(address, &pki.device).await;
        self::pulls(address, &pki.device, &pulls, &frames).await;
    });
}

/// Requests for an empty batch, so that the connection is what they cost.
async fn handshakes(address: SocketAddr, device: &Device) {
    let pooled = TransportConfig::default();
    // Keeps no connection, but the session it can resume.
    let resuming = TransportConfig {
        max_idle: 0,
        ..TransportConfig::default()
    };
    let mut new = Times::default();
    for n in 0..WARM_UP + REQUESTS {
        let started = Clocks::now();
        let transport = connect(address, device, &pooled);
        transport.events(query(0)).await.unwrap();
        new.push(n, started);
    }
    println!("a request, new connection:     {new}");
    for (name, config) in [
        ("a request, session resumed:   ", resuming),
        ("a request, connection open:   ", pooled),
    ] {
        let transport = connect(address, device, &config);
        let mut times = Times::default();
        for n in 0..WARM_UP + REQUESTS {
            let started = Clocks::now();
            transport.events(query(0)).await.unwrap();
            times.push(n, started);
        }
        println!("{name} {times}");
    }
}

async fn pulls(address: SocketAddr, device: &Device, pulls: &[Vec<u8>], frames: &[Bytes]) {
    let transport = connect(address, device, &TransportConfig::default());
    transport.events(query(0)).await.unwrap();
    let (mut whole, mut decode, mut parse) = Default::default();
    // The first round warms up.
    for round in 0..3 {
        for (n, (json, frame)) in pulls.iter().zip(frames).enumerate() {
            let counted = if round == 0 { 0 } else { WARM_UP };
            let started = Clocks::now();
            let batch = transport.events(query(n + 1)).await.unwrap();
            Times::push(&mut whole, counted, started);
            assert!(!batch.events.is_empty());

            let started = Clocks::now();
            let decoded = zstd::stream::decode_all(&frame[..]).unwrap();
            Times::push(&mut decode, counted, started);
            assert_eq!(decoded.len(), json.len());

            let started = Clocks::now();
            let parsed: EventBatch = serde_json::from_slice(json).unwrap();
            Times::push(&mut parse, counted, started);
            assert_eq!(parsed, batch);
        }
    }
    let kb = |sizes: &mut dyn Iterator<Item = usize>| sizes.sum::<usize>() / pulls.len() / 1_000;
    println!(
        "a pull, {} KB of JSON in {} KB on average:\n  whole        {whole}\n  \
         zstd alone   {decode}\n  parse alone  {parse}",
        kb(&mut pulls.iter().map(Vec::len)),
        kb(&mut frames.iter().map(Bytes::len)),
    );
}

/// The batches as the server's JSON.
fn json_pulls() -> Vec<Vec<u8>> {
    if let Some(dir) = std::env::var_os("PULLS") {
        let files = std::fs::read_dir(dir).unwrap();
        return files
            .map(|file| std::fs::read(file.unwrap().path()).unwrap())
            .collect();
    }
    let mut log = Log::new();
    let batches = std::iter::from_fn(|| log.pull())
        .skip(SKIPPED)
        .take(PULLS)
        .map(|events| {
            serde_json::to_vec(&EventBatch {
                from: Seq(1),
                events,
            })
        });
    batches.collect::<Result<_, _>>().unwrap()
}

/// Asks for the `n`th frame, counted from 1; 0 is an empty batch.
fn query(n: usize) -> EventsQuery {
    EventsQuery {
        after: Seq(n as u64),
        wait: None,
        limit: None,
    }
}

fn connect(
    address: SocketAddr,
    device: &Device,
    config: &TransportConfig,
) -> Arc<impl Transport + use<>> {
    let address = address.to_string().parse().unwrap();
    HttpsConnector::new(config.clone())
        .connect(&address, device, &ExpectedRun::default())
        .unwrap()
}

/// Answers `GET /v1/events?after=<n>` from a thread of its own, for as long as
/// the process runs.
fn serve(pki: &Pki, frames: Vec<Bytes>) -> SocketAddr {
    let acceptor = pki.acceptor();
    let empty = serde_json::to_vec(&EventBatch {
        from: Seq(1),
        events: Vec::new(),
    });
    let empty = Bytes::from(empty.unwrap());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let answer = move |request: &Request<hyper::body::Incoming>| {
        let query = request.uri().query().unwrap_or_default();
        let after = query
            .split('&')
            .find_map(|pair| pair.strip_prefix("after="));
        let after: usize = after.unwrap().parse().unwrap();
        let Some(frame) = after.checked_sub(1).map(|n| frames[n].clone()) else {
            return Response::new(Full::new(empty.clone()));
        };
        let mut response = Response::new(Full::new(frame));
        let zstd = HeaderValue::from_static(skywave_proto::encoding::ZSTD);
        response.headers_mut().insert(CONTENT_ENCODING, zstd);
        response
    };
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let listener = TcpListener::from_std(listener).unwrap();
            loop {
                let (tcp, _) = listener.accept().await.unwrap();
                tcp.set_nodelay(true).unwrap();
                let (acceptor, answer) = (acceptor.clone(), answer.clone());
                tokio::spawn(async move {
                    // The client may be gone before the handshake ends.
                    let Ok(tls) = acceptor.accept(tcp).await else {
                        return;
                    };
                    let service = service_fn(move |request| {
                        let response = answer(&request);
                        async move { Ok::<_, Infallible>(response) }
                    });
                    let http = hyper::server::conn::http1::Builder::new();
                    drop(http.serve_connection(TokioIo::new(tls), service).await);
                });
            }
        });
    });
    address
}

/// A CA, and the server's and the device's certificates by it, with keys as
/// skywaved and the device make them.
struct Pki {
    server_cert: String,
    server_key: String,
    device: Device,
}

impl Pki {
    fn new() -> Pki {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign];
        let ca_cert_pem = params.self_signed(&key).unwrap().pem();
        let ca = Issuer::new(params, key);
        let signed = |names: Vec<String>| {
            let key = KeyPair::generate().unwrap();
            let cert = CertificateParams::new(names).unwrap();
            let cert = cert.signed_by(&key, &ca).unwrap();
            (cert.pem(), key.serialize_pem())
        };
        let (server_cert, server_key) = signed(vec!["127.0.0.1".into()]);
        let (cert_pem, key_pem) = signed(Vec::new());
        Pki {
            // The CA goes along, as skywaved sends it.
            server_cert: server_cert + &ca_cert_pem,
            server_key,
            device: Device {
                id: DeviceId::new(),
                cert_pem,
                key_pem,
                ca_cert_pem,
            },
        }
    }

    fn acceptor(&self) -> TlsAcceptor {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let certs = |pem: &str| -> Vec<CertificateDer<'static>> {
            CertificateDer::pem_slice_iter(pem.as_bytes())
                .collect::<Result<_, _>>()
                .unwrap()
        };
        let mut roots = RootCertStore::empty();
        roots.add_parsable_certificates(certs(&self.device.ca_cert_pem));
        let verifier =
            WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider.clone())
                .build()
                .unwrap();
        let key = PrivateKeyDer::from_pem_slice(self.server_key.as_bytes()).unwrap();
        let mut config = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_client_cert_verifier(verifier)
            .with_single_cert(certs(&self.server_cert), key)
            .unwrap();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        TlsAcceptor::from(Arc::new(config))
    }
}

/// A paired device's credentials.
struct Device {
    id: DeviceId,
    cert_pem: String,
    key_pem: String,
    ca_cert_pem: String,
}

impl Identity for Device {
    fn device_id(&self) -> DeviceId {
        self.id
    }

    fn device_cert_pem(&self) -> &str {
        &self.cert_pem
    }

    fn ca_cert_pem(&self) -> &str {
        &self.ca_cert_pem
    }

    fn device_key(&self) -> DeviceKey<'_> {
        DeviceKey::Pem(&self.key_pem)
    }
}

/// The time, and this thread's CPU time so far.
#[derive(Clone, Copy)]
struct Clocks {
    wall: Instant,
    cpu: Duration,
}

impl Clocks {
    fn now() -> Clocks {
        let cpu = clock_gettime(ClockId::ThreadCPUTime);
        Clocks {
            wall: Instant::now(),
            cpu: Duration::try_from(cpu).unwrap(),
        }
    }
}

/// What steps of one kind took.
#[derive(Default)]
struct Times {
    wall: Vec<Duration>,
    cpu: Vec<Duration>,
}

impl Times {
    /// Takes the `n`th step's time, but for the first [`WARM_UP`].
    fn push(&mut self, n: usize, started: Clocks) {
        let now = Clocks::now();
        if n >= WARM_UP {
            self.wall.push(now.wall - started.wall);
            self.cpu.push(now.cpu.saturating_sub(started.cpu));
        }
    }
}

impl std::fmt::Display for Times {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (wall, cpu) = (&mut self.wall.clone(), &mut self.cpu.clone());
        write!(f, "wall {}; cpu {}", figures(wall), figures(cpu))
    }
}
