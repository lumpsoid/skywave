//! Speech to text (D69): `POST /v1/transcribe` over real TLS on 127.0.0.1,
//! against a fake transcriber, an OpenAI-compatible API served on
//! 127.0.0.1, and a program. Recordings are staged with `PUT
//! /v1/attachments/{sha256}`, as a device stages them.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "an integration test: a failed step fails the test"
)]
#![allow(unsafe_code, reason = "a test sets the API key's environment variable")]

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::HeaderMap;
use axum::routing::post;
use bytes::Bytes;
use chrono::Utc;
use futures_util::future::BoxFuture;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1::{self, SendRequest};
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use rcgen::{CertificateParams, KeyPair};
use rustls::RootCertStore;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use skywave_proto::{
    ContentHash, HelloResponse, PairRequest, PairResponse, TranscribeRequest, TranscribeResult,
    UploadResult, limits, path,
};
use skywaved::agent::fake::Gate;
use skywaved::attachments::Staging;
use skywaved::config::ProcessEnv;
use skywaved::identity::ServerIdentity;
use skywaved::server::{Server, ServerOptions};
use skywaved::transcribe::{
    ApiConfig, ApiKey, ApiTranscriber, AudioType, CommandTranscriber, Transcriber,
};
use skywaved::{EventLog, Storage, pairing};
use tempfile::TempDir;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio_rustls::TlsConnector;

/// An Ogg page header and a little after it: what the server sniffs.
const OGG: &[u8] = b"OggS\x00\x02\x00\x00\x00\x00\x00\x00\x00\x00recording";

// ---------------------------------------------------------------------------
// The server and a paired device

struct Fixture {
    _tmp: TempDir,
    storage: Storage,
    addr: SocketAddr,
    identity: Arc<ServerIdentity>,
    creds: (String, String),
    _stop: oneshot::Sender<()>,
}

impl Fixture {
    async fn start(transcriber: Option<Arc<dyn Transcriber>>) -> Fixture {
        Fixture::start_with(ServerOptions {
            transcriber,
            ..ServerOptions::default()
        })
        .await
    }

    async fn start_with(options: ServerOptions) -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let storage = Storage::open(tmp.path().join("data")).unwrap();
        let identity =
            Arc::new(ServerIdentity::bootstrap(&storage.dir, &["localhost".into()]).unwrap());
        let log = EventLog::open(&storage.db, vec![tmp.path().to_owned()]).unwrap();
        let server = Server::bind_with(
            "127.0.0.1:0".parse().unwrap(),
            &storage.dir,
            identity.clone(),
            log,
            options,
        )
        .await
        .unwrap();
        let addr = server.local_addr();
        let (stop, stopped) = oneshot::channel::<()>();
        tokio::spawn(server.serve(async {
            let _ = stopped.await;
        }));
        let issued =
            pairing::issue_code(storage.db.conn(), Utc::now(), pairing::DEFAULT_TTL).unwrap();
        let key = KeyPair::generate().unwrap();
        let request = PairRequest {
            code: issued.code.to_string(),
            csr_pem: CertificateParams::default()
                .serialize_request(&key)
                .unwrap()
                .pem()
                .unwrap(),
            device_name: "phone".into(),
        };
        let mut anonymous = Client::connect(addr, identity.ca_cert_der(), None).await;
        let (status, body) = anonymous
            .send(Method::POST, path::PAIR, json(&request))
            .await;
        assert_eq!(status, StatusCode::OK);
        let paired: PairResponse = serde_json::from_slice(&body).unwrap();
        Fixture {
            _tmp: tmp,
            storage,
            addr,
            identity,
            creds: (paired.device_cert_pem, key.serialize_pem()),
            _stop: stop,
        }
    }

    async fn device(&self) -> Client {
        Client::connect(self.addr, self.identity.ca_cert_der(), Some(&self.creds)).await
    }

    fn staged(&self, hash: ContentHash) -> bool {
        Staging::new(self.storage.dir.attachments_dir()).contains(hash)
    }
}

struct Client {
    sender: SendRequest<Full<Bytes>>,
}

impl Client {
    async fn connect(addr: SocketAddr, ca_der: &[u8], creds: Option<&(String, String)>) -> Client {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from(ca_der.to_vec())).unwrap();
        let builder = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots);
        let config = match creds {
            None => builder.with_no_client_auth(),
            Some((cert_pem, key_pem)) => {
                let chain = CertificateDer::pem_slice_iter(cert_pem.as_bytes())
                    .collect::<Result<Vec<_>, _>>()
                    .unwrap();
                let key = PrivateKeyDer::from_pem_slice(key_pem.as_bytes()).unwrap();
                builder.with_client_auth_cert(chain, key).unwrap()
            }
        };
        let tcp = TcpStream::connect(addr).await.unwrap();
        let tls = TlsConnector::from(Arc::new(config))
            .connect(ServerName::try_from("localhost").unwrap(), tcp)
            .await
            .unwrap();
        let (sender, conn) = http1::handshake(TokioIo::new(tls)).await.unwrap();
        tokio::spawn(conn);
        Client { sender }
    }

    async fn send(&mut self, method: Method, uri: &str, body: Bytes) -> (StatusCode, Bytes) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost")
            .header(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
        self.sender.ready().await.unwrap();
        let resp = self
            .sender
            .send_request(req.body(Full::new(body)).unwrap())
            .await
            .unwrap();
        let status = resp.status();
        (status, resp.into_body().collect().await.unwrap().to_bytes())
    }

    async fn hello(&mut self) -> HelloResponse {
        let (status, body) = self.send(Method::GET, path::HELLO, Bytes::new()).await;
        assert_eq!(status, StatusCode::OK);
        serde_json::from_slice(&body).unwrap()
    }

    /// Stages `bytes` as a device does, and gives their hash.
    async fn stage(&mut self, bytes: &[u8]) -> ContentHash {
        let hash = ContentHash::of(bytes);
        let (status, body) = self
            .send(
                Method::PUT,
                &path::attachment(hash),
                Bytes::copy_from_slice(bytes),
            )
            .await;
        assert_eq!(status, StatusCode::OK);
        assert!(matches!(
            serde_json::from_slice(&body).unwrap(),
            UploadResult::Stored { .. }
        ));
        hash
    }

    async fn transcribe_status(&mut self, audio: ContentHash) -> (StatusCode, Bytes) {
        self.send(
            Method::POST,
            path::TRANSCRIBE,
            json(&TranscribeRequest { audio }),
        )
        .await
    }

    async fn transcribe(&mut self, audio: ContentHash) -> TranscribeResult {
        let (status, body) = self.transcribe_status(audio).await;
        assert_eq!(status, StatusCode::OK);
        serde_json::from_slice(&body).unwrap()
    }
}

fn json(value: &impl serde::Serialize) -> Bytes {
    serde_json::to_vec(value).unwrap().into()
}

fn text(text: &str) -> TranscribeResult {
    TranscribeResult::Text { text: text.into() }
}

// ---------------------------------------------------------------------------
// A fake transcriber

/// Answers from a script, then "hello there"; waits on `gate` when it has
/// one. Counts its calls.
#[derive(Default)]
struct Fake {
    calls: AtomicUsize,
    gate: Option<Gate>,
    answers: Mutex<VecDeque<Result<String, String>>>,
    kinds: Mutex<Vec<AudioType>>,
}

impl Fake {
    fn answering(answers: impl IntoIterator<Item = Result<String, String>>) -> Arc<Fake> {
        Arc::new(Fake {
            answers: Mutex::new(answers.into_iter().collect()),
            ..Fake::default()
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl Transcriber for Fake {
    fn transcribe<'a>(
        &'a self,
        audio: &'a Path,
        kind: AudioType,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            assert!(audio.is_file(), "the recording is staged while it is sent");
            self.kinds.lock().unwrap().push(kind);
            if let Some(gate) = &self.gate {
                gate.opened().await;
            }
            let answer = self.answers.lock().unwrap().pop_front();
            answer.unwrap_or_else(|| Ok("hello there".into()))
        })
    }
}

// ---------------------------------------------------------------------------
// Jobs

#[tokio::test(flavor = "multi_thread")]
async fn without_transcribe_hello_says_so_and_nothing_is_transcribed() {
    let f = Fixture::start(None).await;
    let mut device = f.device().await;
    assert!(!device.hello().await.transcribe);
    let audio = device.stage(OGG).await;
    assert_eq!(
        device.transcribe(audio).await,
        TranscribeResult::Unavailable
    );
    assert!(f.staged(audio), "an unavailable request touches nothing");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_staged_recording_becomes_text_and_goes() {
    let fake = Fake::answering([Ok("  run the tests again \n".into())]);
    let f = Fixture::start(Some(fake.clone())).await;
    let mut device = f.device().await;
    assert!(device.hello().await.transcribe);
    let audio = device.stage(OGG).await;

    assert_eq!(device.transcribe(audio).await, text("run the tests again"));
    assert!(!f.staged(audio), "the recording goes with its transcript");
    assert_eq!(*fake.kinds.lock().unwrap(), [AudioType::Ogg]);
    // A retry, say after a lost reply, gets the transcript kept.
    assert_eq!(device.transcribe(audio).await, text("run the tests again"));
    assert_eq!(fake.calls(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_not_a_recording_it_can_send_is_refused_unsent() {
    let fake = Fake::answering([]);
    let f = Fixture::start(Some(fake.clone())).await;
    let mut device = f.device().await;

    let never = ContentHash::of(b"never uploaded");
    assert_eq!(device.transcribe(never).await, TranscribeResult::NotStaged);

    let png = device.stage(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR").await;
    assert_eq!(device.transcribe(png).await, TranscribeResult::NotAudio);
    assert!(f.staged(png), "a refused file stays staged");

    // Past the limit, sparse: only its first bytes are real.
    let big = ContentHash::of(b"a long recording");
    let path = Staging::new(f.storage.dir.attachments_dir()).path(big);
    std::fs::write(&path, OGG).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(limits::TRANSCRIBE_AUDIO_MAX_BYTES + 1)
        .unwrap();
    assert_eq!(device.transcribe(big).await, TranscribeResult::TooLarge);

    assert_eq!(fake.calls(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failure_keeps_the_recording_and_a_retry_tries_again() {
    let fake = Fake::answering([Err("429 Too Many Requests: slow down".into())]);
    let f = Fixture::start(Some(fake.clone())).await;
    let mut device = f.device().await;
    let audio = device.stage(OGG).await;

    assert_eq!(
        device.transcribe(audio).await,
        TranscribeResult::Failed {
            reason: "429 Too Many Requests: slow down".into()
        }
    );
    assert!(f.staged(audio));
    assert_eq!(device.transcribe(audio).await, text("hello there"));
    assert_eq!(fake.calls(), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_waits_too_long_is_a_503_and_a_retry_gets_the_outcome() {
    let gate = Gate::new();
    let fake = Arc::new(Fake {
        gate: Some(gate.clone()),
        ..Fake::default()
    });
    let f = Fixture::start_with(ServerOptions {
        transcriber: Some(fake.clone()),
        transcribe_wait: Duration::from_millis(200),
        ..ServerOptions::default()
    })
    .await;
    let mut device = f.device().await;
    let audio = device.stage(OGG).await;

    let (status, _) = device.transcribe_status(audio).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    // Still running: the retry joins the job rather than starting one.
    let (status, _) = device.transcribe_status(audio).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    gate.open();
    assert_eq!(device.transcribe(audio).await, text("hello there"));
    assert_eq!(fake.calls(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_past_its_deadline_fails_and_keeps_the_recording() {
    let fake = Arc::new(Fake {
        gate: Some(Gate::new()),
        ..Fake::default()
    });
    let f = Fixture::start_with(ServerOptions {
        transcriber: Some(fake.clone()),
        transcribe_deadline: Duration::from_millis(100),
        ..ServerOptions::default()
    })
    .await;
    let mut device = f.device().await;
    let audio = device.stage(OGG).await;
    assert_eq!(
        device.transcribe(audio).await,
        TranscribeResult::Failed {
            reason: "timed out".into()
        }
    );
    assert!(f.staged(audio));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_malformed_request_is_a_400() {
    let f = Fixture::start(Some(Fake::answering([]))).await;
    let mut device = f.device().await;
    let (status, _) = device
        .send(
            Method::POST,
            path::TRANSCRIBE,
            Bytes::from_static(br#"{"audio":"not a hash"}"#),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// ---------------------------------------------------------------------------
// An OpenAI-compatible API

/// What the fake API saw of each request: its authorization header and
/// body.
type Seen = Arc<Mutex<Vec<(Option<String>, Vec<u8>)>>>;

/// Serves `POST /v1/audio/transcriptions` on 127.0.0.1, answering `status`
/// with `body`; gives its base URL.
async fn fake_api(status: StatusCode, body: &'static str) -> (String, Seen) {
    let seen: Seen = Arc::default();
    let app = Router::new().route(
        "/v1/audio/transcriptions",
        post({
            let seen = seen.clone();
            move |headers: HeaderMap, request: Bytes| async move {
                let auth = headers
                    .get(header::AUTHORIZATION)
                    .map(|value| value.to_str().unwrap().to_owned());
                seen.lock().unwrap().push((auth, request.to_vec()));
                (status, body)
            }
        }),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/v1/"), seen)
}

fn api(url: String, api_key: Option<ApiKey>) -> Arc<dyn Transcriber> {
    // SAFETY: tests in this binary set no other variable and read this one
    // only here.
    unsafe { std::env::set_var("SKYWAVE_TEST_STT_KEY", "sk-test") };
    Arc::new(
        ApiTranscriber::new(
            &ApiConfig {
                url,
                model: "openai/whisper-large-v3".into(),
                language: Some("en".into()),
                api_key,
            },
            &ProcessEnv,
        )
        .unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn the_api_gets_the_recording_as_a_form_with_the_key() {
    let (url, seen) = fake_api(StatusCode::OK, r#"{"text":" fix the build ","usage":{}}"#).await;
    let key = Some(ApiKey::Env("SKYWAVE_TEST_STT_KEY".into()));
    let f = Fixture::start(Some(api(url, key))).await;
    let mut device = f.device().await;
    let audio = device.stage(OGG).await;

    assert_eq!(device.transcribe(audio).await, text("fix the build"));
    let seen = seen.lock().unwrap();
    let (auth, body) = &seen[0];
    assert_eq!(auth.as_deref(), Some("Bearer sk-test"));
    let body = String::from_utf8_lossy(body);
    for part in [
        "name=\"model\"\r\n\r\nopenai/whisper-large-v3\r\n",
        "name=\"language\"\r\n\r\nen\r\n",
        "name=\"file\"; filename=\"recording.ogg\"\r\nContent-Type: audio/ogg\r\n\r\nOggS",
    ] {
        assert!(body.contains(part), "{part:?} not in {body:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_api_error_is_a_failure_in_its_words() {
    let (url, seen) = fake_api(
        StatusCode::UNAUTHORIZED,
        r#"{"error":{"message":"No auth credentials found","code":401}}"#,
    )
    .await;
    let f = Fixture::start(Some(api(url, None))).await;
    let mut device = f.device().await;
    let audio = device.stage(OGG).await;
    assert_eq!(
        device.transcribe(audio).await,
        TranscribeResult::Failed {
            reason: "401 Unauthorized: No auth credentials found".into()
        }
    );
    assert_eq!(seen.lock().unwrap()[0].0, None, "no key, no header");
    assert!(f.staged(audio));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_api_that_is_not_there_is_a_failure() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let f = Fixture::start(Some(api(format!("http://{addr}/v1"), None))).await;
    let mut device = f.device().await;
    let audio = device.stage(OGG).await;
    match device.transcribe(audio).await {
        TranscribeResult::Failed { reason } => {
            assert!(reason.starts_with("connecting to 127.0.0.1"), "{reason}");
        }
        other => panic!("not a failure: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// A program

fn script(dir: &Path, name: &str, body: &str) -> std::path::PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_gets_the_recording_and_its_type_and_prints_the_words() {
    let tmp = tempfile::tempdir().unwrap();
    let audio = tmp.path().join("recording");
    std::fs::write(&audio, OGG).unwrap();
    let stt = script(
        tmp.path(),
        "stt",
        r#"printf '%s %s %s\n' "$1" "$SKYWAVE_AUDIO_TYPE" "$(head -c 4 "$2")""#,
    );
    let program = CommandTranscriber::new(stt, vec!["--fast".into()]);
    assert_eq!(
        program.transcribe(&audio, AudioType::Ogg).await,
        Ok("--fast ogg OggS\n".into())
    );

    let failing = script(
        tmp.path(),
        "failing",
        "echo loading >&2; echo 'no model at /m' >&2; echo partial; exit 3",
    );
    let program = CommandTranscriber::new(failing, vec![]);
    assert_eq!(
        program.transcribe(&audio, AudioType::Ogg).await,
        Err("no model at /m".into())
    );

    let missing = CommandTranscriber::new(tmp.path().join("missing"), vec![]);
    assert!(
        missing
            .transcribe(&audio, AudioType::Ogg)
            .await
            .unwrap_err()
            .starts_with("starting ")
    );
}
