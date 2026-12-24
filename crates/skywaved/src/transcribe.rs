//! Speech to text (D69): `POST /v1/transcribe` turns a recording a device
//! staged (`PUT /v1/attachments/{sha256}`) into text, through the provider
//! `[transcribe]` configures. The server is the one place that holds the
//! provider's address and key; devices only ever talk to the server.
//!
//! **Providers.** [`ApiTranscriber`] posts the recording to an
//! OpenAI-compatible `audio/transcriptions` endpoint (OpenAI, OpenRouter,
//! Groq, a local whisper.cpp or faster-whisper server). [`CommandTranscriber`]
//! runs a program with the recording's path and reads the words from its
//! stdout.
//!
//! **Jobs** ([`Transcriptions`]) are keyed by the recording's sha256. The
//! first request starts the job on a task of its own; a request for a
//! recording being transcribed waits for the same job. A request that waits
//! too long is a 503 while the job goes on, and a retry gets its outcome: the
//! hash, not a timeout, decides what a retry sees. A transcript is kept for
//! [`TRANSCRIPT_KEEP`] in memory, and the recording is removed from staging
//! as soon as it has one. A failed job is forgotten and leaves the recording
//! staged, so a retry tries again. Nothing is stored in the database.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures_util::future::BoxFuture;
use http_body_util::{BodyExt, Full, Limited};
use hyper::client::conn::http1;
use hyper::header::{self, HeaderValue};
use hyper::{Method, Request, Uri};
use hyper_util::rt::TokioIo;
use rustls_pki_types::ServerName;
use skywave_proto::{ContentHash, TranscribeResult, limits};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_rustls::TlsConnector;

use crate::agent::mapper::cut_line;
use crate::attachments::Staging;
use crate::config::Env;
use crate::lock;

/// How long a provider gets for one recording before the job fails.
pub const TRANSCRIBE_DEADLINE: Duration = Duration::from_secs(300);
/// Longest a `POST /v1/transcribe` waits for its job before the reply is a
/// 503 (the default of `ServerOptions::transcribe_wait`); the job goes on.
pub const TRANSCRIBE_WAIT: Duration = Duration::from_secs(20);
/// How long a transcript is kept for a retry of its request.
pub const TRANSCRIPT_KEEP: Duration = Duration::from_secs(3600);
/// Most bytes of a provider's response read: a transcript at its limit,
/// JSON-escaped, with room to spare.
const RESPONSE_MAX_BYTES: usize = 2 * limits::MESSAGE_MAX_BYTES + 64 * 1024;
/// Most bytes of a command's stderr read, for its last line.
const STDERR_MAX_BYTES: u64 = 64 * 1024;
/// The bytes [`AudioType::sniff`] needs.
const SNIFF_LEN: usize = 12;
/// The failure of a job whose task stopped without an answer.
const STOPPED: &str = "the transcription stopped";
/// The failure of a transcript longer than a message may be.
const TOO_LONG: &str = "the transcript is longer than a message";

/// `[transcribe]`, resolved: where recordings are sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranscribeConfig {
    /// An OpenAI-compatible transcription API (`url`).
    Api(ApiConfig),
    /// A program given the recording's path, printing its words
    /// (`command`).
    Command { program: PathBuf, args: Vec<String> },
}

/// `[transcribe]` with `url`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiConfig {
    /// The API's base, such as `https://openrouter.ai/api/v1`; recordings go
    /// to `<url>/audio/transcriptions`.
    pub url: String,
    pub model: String,
    /// The language spoken, as ISO-639-1 (`en`); `None` lets the model
    /// tell.
    pub language: Option<String>,
    /// Where the API key is read from at startup; `None` sends none (a
    /// local server).
    pub api_key: Option<ApiKey>,
}

/// Where an API key is read from. The config holds only this, never the
/// key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiKey {
    /// A file holding the key (`api_key_file`), surrounding whitespace
    /// dropped.
    File(PathBuf),
    /// An environment variable (`api_key_env`).
    Env(String),
}

/// A recording format a provider takes, told from the file's first bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioType {
    Ogg,
    Webm,
    Mp4,
    Wav,
    Flac,
    Mp3,
}

impl AudioType {
    /// The type `head`, a file's first bytes, starts; `None` for anything
    /// else.
    pub fn sniff(head: &[u8]) -> Option<AudioType> {
        match head {
            [b'O', b'g', b'g', b'S', ..] => Some(AudioType::Ogg),
            [0x1A, 0x45, 0xDF, 0xA3, ..] => Some(AudioType::Webm),
            [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some(AudioType::Mp4),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'A',
                b'V',
                b'E',
                ..,
            ] => Some(AudioType::Wav),
            [b'f', b'L', b'a', b'C', ..] => Some(AudioType::Flac),
            [b'I', b'D', b'3', ..] => Some(AudioType::Mp3),
            // An MPEG audio frame sync with layer III.
            [0xFF, second, ..] if second & 0xE6 == 0xE2 => Some(AudioType::Mp3),
            _ => None,
        }
    }

    /// The extension a provider tells the format from.
    pub fn extension(self) -> &'static str {
        match self {
            AudioType::Ogg => "ogg",
            AudioType::Webm => "webm",
            AudioType::Mp4 => "m4a",
            AudioType::Wav => "wav",
            AudioType::Flac => "flac",
            AudioType::Mp3 => "mp3",
        }
    }

    fn mime(self) -> &'static str {
        match self {
            AudioType::Ogg => "audio/ogg",
            AudioType::Webm => "audio/webm",
            AudioType::Mp4 => "audio/mp4",
            AudioType::Wav => "audio/wav",
            AudioType::Flac => "audio/flac",
            AudioType::Mp3 => "audio/mpeg",
        }
    }
}

/// Turns a recording into text.
pub trait Transcriber: Send + Sync + 'static {
    /// The words of the recording at `audio`, of type `kind`, or why not.
    /// The caller bounds the future with [`TRANSCRIBE_DEADLINE`] and drops
    /// it past that, so an implementation needs no deadline of its own but
    /// must stop its work when dropped.
    fn transcribe<'a>(
        &'a self,
        audio: &'a Path,
        kind: AudioType,
    ) -> BoxFuture<'a, Result<String, String>>;
}

/// The transcription jobs of `POST /v1/transcribe`, by recording; see the
/// module docs.
#[derive(Clone)]
pub struct Transcriptions(Arc<Jobs>);

struct Jobs {
    transcriber: Option<Arc<dyn Transcriber>>,
    staging: Staging,
    deadline: Duration,
    jobs: Mutex<HashMap<ContentHash, Job>>,
}

enum Job {
    /// Being transcribed; `done` gets the outcome.
    Running(watch::Receiver<Option<TranscribeResult>>),
    /// Transcribed at `at`; the recording is gone.
    Done { text: String, at: Instant },
}

impl Transcriptions {
    /// Jobs that send staged recordings to `transcriber`, each within
    /// `deadline`; `None` transcribes nothing.
    pub fn new(
        transcriber: Option<Arc<dyn Transcriber>>,
        staging: Staging,
        deadline: Duration,
    ) -> Transcriptions {
        Transcriptions(Arc::new(Jobs {
            transcriber,
            staging,
            deadline,
            jobs: Mutex::new(HashMap::new()),
        }))
    }

    /// Whether recordings are transcribed at all (`hello`'s `transcribe`).
    pub fn offered(&self) -> bool {
        self.0.transcriber.is_some()
    }

    /// The outcome of transcribing the staged recording `audio`: starts the
    /// job, joins the one running, or answers the transcript kept.
    pub async fn transcribe(&self, audio: ContentHash) -> TranscribeResult {
        let Some(transcriber) = self.0.transcriber.clone() else {
            return TranscribeResult::Unavailable;
        };
        let mut done = {
            let mut jobs = lock(&self.0.jobs);
            jobs.retain(
                |_, job| !matches!(job, Job::Done { at, .. } if at.elapsed() >= TRANSCRIPT_KEEP),
            );
            match jobs.get(&audio) {
                Some(Job::Done { text, .. }) => {
                    return TranscribeResult::Text { text: text.clone() };
                }
                Some(Job::Running(done)) => done.clone(),
                None => {
                    let (publish, done) = watch::channel(None);
                    jobs.insert(audio, Job::Running(done.clone()));
                    let jobs = self.clone();
                    tokio::spawn(async move {
                        let result = jobs.attempt(transcriber.as_ref(), audio).await;
                        jobs.settle(audio, &result);
                        publish.send_replace(Some(result));
                    });
                    done
                }
            }
        };
        let outcome = done
            .wait_for(Option::is_some)
            .await
            .map(|result| result.clone());
        #[expect(
            clippy::expect_used,
            reason = "wait_for returns once the outcome is Some"
        )]
        match outcome {
            Ok(result) => result.expect("waited for an outcome"),
            // The job's task ended without one (it panicked): forget it, so
            // a retry starts again.
            Err(_) => {
                let mut jobs = lock(&self.0.jobs);
                if matches!(jobs.get(&audio), Some(Job::Running(running)) if running.same_channel(&done))
                {
                    jobs.remove(&audio);
                }
                TranscribeResult::Failed {
                    reason: STOPPED.into(),
                }
            }
        }
    }

    /// Records the job's outcome: a transcript is kept, anything else
    /// forgotten so a retry tries again.
    fn settle(&self, audio: ContentHash, result: &TranscribeResult) {
        let mut jobs = lock(&self.0.jobs);
        match result {
            TranscribeResult::Text { text } => {
                jobs.insert(
                    audio,
                    Job::Done {
                        text: text.clone(),
                        at: Instant::now(),
                    },
                );
            }
            _ => {
                jobs.remove(&audio);
            }
        }
    }

    /// One transcription of the staged recording `audio`, which goes once
    /// it has a transcript.
    async fn attempt(&self, transcriber: &dyn Transcriber, audio: ContentHash) -> TranscribeResult {
        let path = self.0.staging.path(audio);
        let kind = match recording(&path).await {
            Ok(kind) => kind,
            Err(refusal) => return refusal,
        };
        let text = match tokio::time::timeout(self.0.deadline, transcriber.transcribe(&path, kind))
            .await
        {
            Ok(Ok(text)) => text,
            Ok(Err(reason)) => {
                tracing::warn!(%reason, "transcription failed");
                return TranscribeResult::Failed {
                    reason: cut_line(&reason, limits::REFUSAL_MAX_CHARS).0,
                };
            }
            Err(_) => {
                tracing::warn!(reason = "timed out", "transcription failed");
                return TranscribeResult::Failed {
                    reason: "timed out".into(),
                };
            }
        };
        let text = text.trim();
        if text.len() > limits::MESSAGE_MAX_BYTES {
            return TranscribeResult::Failed {
                reason: TOO_LONG.into(),
            };
        }
        // The recording has done its work: it goes now, not with staging's
        // eviction.
        match tokio::fs::remove_file(&path).await {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => tracing::warn!(%error, "cannot remove a transcribed recording"),
        }
        TranscribeResult::Text { text: text.into() }
    }
}

/// The type of the staged recording at `path`, or the answer refusing it.
async fn recording(path: &Path) -> Result<AudioType, TranscribeResult> {
    let failed = |error: std::io::Error| {
        tracing::warn!(%error, "cannot read a staged recording");
        TranscribeResult::Failed {
            reason: cut_line(&error.to_string(), limits::REFUSAL_MAX_CHARS).0,
        }
    };
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(TranscribeResult::NotStaged);
        }
        Err(error) => return Err(failed(error)),
    };
    let size = file.metadata().await.map_err(failed)?.len();
    if size > limits::TRANSCRIBE_AUDIO_MAX_BYTES {
        return Err(TranscribeResult::TooLarge);
    }
    let mut head = Vec::with_capacity(SNIFF_LEN);
    (&mut file)
        .take(SNIFF_LEN as u64)
        .read_to_end(&mut head)
        .await
        .map_err(failed)?;
    AudioType::sniff(&head).ok_or(TranscribeResult::NotAudio)
}

/// An OpenAI-compatible transcription API: `POST <url>/audio/transcriptions`
/// with the recording as multipart form data, answered with `{"text": ...}`.
/// One connection per recording, HTTP/1.1, no proxy and no redirects.
pub struct ApiTranscriber {
    endpoint: Uri,
    host: String,
    port: u16,
    /// `None` for `http`.
    tls: Option<(TlsConnector, ServerName<'static>)>,
    model: String,
    language: Option<String>,
    key: Option<String>,
}

impl ApiTranscriber {
    /// A client for `config`, its key read now; an error says what is
    /// wrong.
    pub fn new(config: &ApiConfig, env: &impl Env) -> Result<ApiTranscriber, String> {
        let endpoint: Uri = format!("{}/audio/transcriptions", config.url.trim_end_matches('/'))
            .parse()
            .map_err(|error| format!("`url` is not a URL: {error}"))?;
        let https = match endpoint.scheme_str() {
            Some("https") => true,
            Some("http") => false,
            _ => return Err("`url` must start with http:// or https://".into()),
        };
        let host = endpoint
            .host()
            .ok_or("`url` names no host")?
            .trim_start_matches('[')
            .trim_end_matches(']')
            .to_owned();
        let port = endpoint.port_u16().unwrap_or(if https { 443 } else { 80 });
        let tls = if https {
            let name = ServerName::try_from(host.clone())
                .map_err(|error| format!("`url` host: {error}"))?;
            Some((TlsConnector::from(Arc::new(client_tls()?)), name))
        } else {
            None
        };
        let key = match &config.api_key {
            None => None,
            Some(ApiKey::File(path)) => {
                let key = std::fs::read_to_string(path).map_err(|error| {
                    format!("reading `api_key_file` {}: {error}", path.display())
                })?;
                Some(key.trim().to_owned())
            }
            Some(ApiKey::Env(name)) => Some(
                env.var(name)
                    .ok_or_else(|| format!("`api_key_env`: {name} is not set"))?
                    .trim()
                    .to_owned(),
            ),
        };
        if key.as_deref() == Some("") {
            return Err("the API key is empty".into());
        }
        Ok(ApiTranscriber {
            endpoint,
            host,
            port,
            tls,
            model: config.model.clone(),
            language: config.language.clone(),
            key,
        })
    }

    /// The multipart body carrying `audio` and the request's fields, and the
    /// boundary separating them.
    fn form(&self, audio: &[u8], kind: AudioType) -> (String, Vec<u8>) {
        let boundary = format!("skywave-{}", uuid::Uuid::new_v4().simple());
        let mut body = Vec::with_capacity(audio.len() + 512);
        let mut field = |name: &str, value: &str| {
            body.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n"
                )
                .as_bytes(),
            );
        };
        field("model", &self.model);
        if let Some(language) = &self.language {
            field("language", language);
        }
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; \
                 filename=\"recording.{}\"\r\nContent-Type: {}\r\n\r\n",
                kind.extension(),
                kind.mime()
            )
            .as_bytes(),
        );
        body.extend_from_slice(audio);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        (boundary, body)
    }

    async fn post(&self, audio: &Path, kind: AudioType) -> Result<String, String> {
        let audio = tokio::fs::read(audio)
            .await
            .map_err(|error| format!("reading the recording: {error}"))?;
        let (boundary, body) = self.form(&audio, kind);
        drop(audio);
        let authority = match self.endpoint.port_u16() {
            Some(port) => format!("{}:{port}", self.endpoint.host().unwrap_or_default()),
            None => self.endpoint.host().unwrap_or_default().to_owned(),
        };
        let path = self
            .endpoint
            .path_and_query()
            .map_or("/", |path| path.as_str())
            .to_owned();
        let mut request = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header(header::HOST, authority)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .header(header::CONTENT_LENGTH, body.len())
            .header(header::ACCEPT, "application/json")
            .header(
                header::USER_AGENT,
                concat!("skywaved/", env!("CARGO_PKG_VERSION")),
            );
        if let Some(key) = &self.key {
            let mut value = HeaderValue::try_from(format!("Bearer {key}"))
                .map_err(|_| "the API key is not a valid header value".to_owned())?;
            value.set_sensitive(true);
            request = request.header(header::AUTHORIZATION, value);
        }
        let request = request
            .body(Full::new(Bytes::from(body)))
            .map_err(|error| error.to_string())?;

        let tcp = TcpStream::connect((self.host.as_str(), self.port))
            .await
            .map_err(|error| format!("connecting to {}: {error}", self.host))?;
        let response = match &self.tls {
            Some((connector, name)) => {
                let tls = connector
                    .connect(name.clone(), tcp)
                    .await
                    .map_err(|error| format!("TLS with {}: {error}", self.host))?;
                send(tls, request).await?
            }
            None => send(tcp, request).await?,
        };
        let (status, body) = response;
        if !status.is_success() {
            return Err(match api_error(&body) {
                Some(message) => format!("{status}: {message}"),
                None => status.to_string(),
            });
        }
        #[derive(serde::Deserialize)]
        struct Transcript {
            text: String,
        }
        serde_json::from_slice::<Transcript>(&body)
            .map(|t| t.text)
            .map_err(|error| format!("the API's answer has no transcript: {error}"))
    }
}

impl Transcriber for ApiTranscriber {
    fn transcribe<'a>(
        &'a self,
        audio: &'a Path,
        kind: AudioType,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(self.post(audio, kind))
    }
}

/// Sends `request` over `io` as HTTP/1.1 and reads the answer, its body at
/// most [`RESPONSE_MAX_BYTES`].
async fn send<T>(io: T, request: Request<Full<Bytes>>) -> Result<(hyper::StatusCode, Bytes), String>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin + 'static,
{
    let (mut sender, conn) = http1::handshake(TokioIo::new(io))
        .await
        .map_err(|error| error.to_string())?;
    // Ends with the connection, when the sender and the response are done.
    tokio::spawn(conn);
    let response = sender
        .send_request(request)
        .await
        .map_err(|error| format!("sending the recording: {error}"))?;
    let status = response.status();
    let body = Limited::new(response.into_body(), RESPONSE_MAX_BYTES)
        .collect()
        .await
        .map_err(|error| format!("reading the API's answer: {error}"))?
        .to_bytes();
    Ok((status, body))
}

/// The message of an OpenAI-style error answer (`{"error": {"message"}}`
/// or `{"error": "..."}`), else its first line when it is text.
fn api_error(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    let message = match serde_json::from_str::<serde_json::Value>(text) {
        Ok(json) => match &json["error"] {
            serde_json::Value::String(message) => message.clone(),
            error => error["message"].as_str()?.to_owned(),
        },
        Err(_) => text
            .lines()
            .find(|line| !line.trim().is_empty())?
            .to_owned(),
    };
    Some(message)
}

/// TLS for a provider: the system's root certificates, HTTP/1.1.
fn client_tls() -> Result<rustls::ClientConfig, String> {
    let found = rustls_native_certs::load_native_certs();
    let mut roots = rustls::RootCertStore::empty();
    let (added, _) = roots.add_parsable_certificates(found.certs);
    if added == 0 {
        let why = found
            .errors
            .first()
            .map_or(String::new(), |error| format!(": {error}"));
        return Err(format!("no system root certificates for https{why}"));
    }
    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|error| error.to_string())?
    .with_root_certificates(roots)
    .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// A program that transcribes: run as `<program> <args>... <recording>`,
/// with `SKYWAVE_AUDIO_TYPE` set to the recording's extension (`ogg`,
/// `m4a`, ...), as the staged file has none. Exit 0 with the words on
/// stdout is a transcript; anything else fails with the last line of its
/// stderr. Killed when the job gives up on it.
pub struct CommandTranscriber {
    program: PathBuf,
    args: Vec<String>,
}

impl CommandTranscriber {
    pub fn new(program: PathBuf, args: Vec<String>) -> CommandTranscriber {
        CommandTranscriber { program, args }
    }

    async fn run(&self, audio: &Path, kind: AudioType) -> Result<String, String> {
        let mut child = tokio::process::Command::new(&self.program)
            .args(&self.args)
            .arg(audio)
            .env("SKYWAVE_AUDIO_TYPE", kind.extension())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("starting {}: {error}", self.program.display()))?;
        #[expect(clippy::expect_used, reason = "the command pipes stdout")]
        let stdout = child.stdout.take().expect("piped stdout");
        #[expect(clippy::expect_used, reason = "the command pipes stderr")]
        let stderr = child.stderr.take().expect("piped stderr");
        // One byte past a message's limit tells a transcript that is too long.
        let (out, err) = tokio::join!(
            read_at_most(stdout, limits::MESSAGE_MAX_BYTES as u64 + 1),
            read_at_most(stderr, STDERR_MAX_BYTES),
        );
        let out = out.map_err(|error| format!("reading the transcript: {error}"))?;
        if out.len() > limits::MESSAGE_MAX_BYTES {
            return Err(TOO_LONG.into());
        }
        let status = child.wait().await.map_err(|error| error.to_string())?;
        if !status.success() {
            let err = err.unwrap_or_default();
            let err = String::from_utf8_lossy(&err);
            return Err(
                match err.lines().rev().find(|line| !line.trim().is_empty()) {
                    Some(line) => line.trim().to_owned(),
                    None => format!("{} {status}", self.program.display()),
                },
            );
        }
        String::from_utf8(out).map_err(|_| "the transcript is not UTF-8".to_owned())
    }
}

impl Transcriber for CommandTranscriber {
    fn transcribe<'a>(
        &'a self,
        audio: &'a Path,
        kind: AudioType,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(self.run(audio, kind))
    }
}

/// Reads `from` to its end or to `max` bytes, whichever comes first.
async fn read_at_most(from: impl AsyncRead + Unpin, max: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    from.take(max).read_to_end(&mut bytes).await?;
    Ok(bytes)
}

/// The transcriber `config` sets up, its key read now.
pub fn transcriber(
    config: &TranscribeConfig,
    env: &impl Env,
) -> Result<Arc<dyn Transcriber>, String> {
    Ok(match config {
        TranscribeConfig::Api(api) => Arc::new(ApiTranscriber::new(api, env)?),
        TranscribeConfig::Command { program, args } => {
            Arc::new(CommandTranscriber::new(program.clone(), args.clone()))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_what_phones_and_tools_record() {
        let wav = b"RIFF\x24\x00\x00\x00WAVEfmt ";
        assert_eq!(AudioType::sniff(b"OggS\x00\x02"), Some(AudioType::Ogg));
        assert_eq!(
            AudioType::sniff(b"\x1A\x45\xDF\xA3\x9f"),
            Some(AudioType::Webm)
        );
        assert_eq!(
            AudioType::sniff(b"\x00\x00\x00\x20ftypM4A "),
            Some(AudioType::Mp4)
        );
        assert_eq!(AudioType::sniff(wav), Some(AudioType::Wav));
        assert_eq!(AudioType::sniff(b"fLaC\x00"), Some(AudioType::Flac));
        assert_eq!(AudioType::sniff(b"ID3\x04"), Some(AudioType::Mp3));
        assert_eq!(AudioType::sniff(b"\xFF\xFB\x90\x00"), Some(AudioType::Mp3));
        // An image, text, a RIFF that is not audio, too few bytes.
        assert_eq!(AudioType::sniff(b"\x89PNG\r\n\x1a\n"), None);
        assert_eq!(AudioType::sniff(b"hello there"), None);
        assert_eq!(AudioType::sniff(b"RIFF\x24\x00\x00\x00WEBPVP8 "), None);
        assert_eq!(AudioType::sniff(b"Ogg"), None);
    }

    #[test]
    fn reads_the_message_of_an_error_answer() {
        assert_eq!(
            api_error(br#"{"error":{"message":"Invalid API key","code":401}}"#).as_deref(),
            Some("Invalid API key")
        );
        assert_eq!(
            api_error(br#"{"error":"model not found"}"#).as_deref(),
            Some("model not found")
        );
        assert_eq!(
            api_error(b"\nBad Gateway\n").as_deref(),
            Some("Bad Gateway")
        );
        assert_eq!(api_error(br#"{"detail":"nope"}"#), None);
        assert_eq!(api_error(b"\xff\xfe"), None);
    }

    #[test]
    fn a_key_comes_from_its_file_or_variable_and_never_empty() {
        struct Vars;
        impl Env for Vars {
            fn var(&self, key: &str) -> Option<String> {
                match key {
                    "STT_KEY" => Some(" sk-env\n".into()),
                    "BLANK" => Some("  ".into()),
                    _ => None,
                }
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("key");
        std::fs::write(&file, "sk-file\n").unwrap();
        let config = |api_key| ApiConfig {
            url: "http://127.0.0.1:8080/v1/".into(),
            model: "whisper-1".into(),
            language: None,
            api_key,
        };
        let key = |api_key| ApiTranscriber::new(&config(api_key), &Vars).map(|t| t.key);
        assert_eq!(key(None), Ok(None));
        assert_eq!(key(Some(ApiKey::File(file))), Ok(Some("sk-file".into())));
        assert_eq!(
            key(Some(ApiKey::Env("STT_KEY".into()))),
            Ok(Some("sk-env".into()))
        );
        assert!(key(Some(ApiKey::Env("MISSING".into()))).is_err());
        assert!(key(Some(ApiKey::Env("BLANK".into()))).is_err());
        assert!(key(Some(ApiKey::File(tmp.path().join("none")))).is_err());
    }

    #[test]
    fn the_endpoint_follows_the_base_url() {
        let api = |url: &str| {
            ApiTranscriber::new(
                &ApiConfig {
                    url: url.into(),
                    model: "m".into(),
                    language: None,
                    api_key: None,
                },
                &crate::config::ProcessEnv,
            )
        };
        let local = api("http://127.0.0.1:8080/v1/").unwrap();
        assert_eq!(
            local.endpoint,
            "http://127.0.0.1:8080/v1/audio/transcriptions"
        );
        assert_eq!((local.host.as_str(), local.port), ("127.0.0.1", 8080));
        assert!(local.tls.is_none());
        let v6 = api("http://[::1]/v1").unwrap();
        assert_eq!((v6.host.as_str(), v6.port), ("::1", 80));
        assert!(api("ftp://example.com/v1").is_err());
        assert!(api("not a url").is_err());
    }

    #[test]
    fn the_form_carries_the_fields_and_the_recording() {
        let api = ApiTranscriber {
            endpoint: Uri::from_static("http://localhost/v1/audio/transcriptions"),
            host: "localhost".into(),
            port: 80,
            tls: None,
            model: "openai/whisper-large-v3".into(),
            language: Some("en".into()),
            key: None,
        };
        let (boundary, body) = api.form(b"OggS-bytes", AudioType::Ogg);
        let expected = format!(
            "--{b}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\nopenai/whisper-large-v3\r\n\
             --{b}\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nen\r\n\
             --{b}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"recording.ogg\"\r\n\
             Content-Type: audio/ogg\r\n\r\nOggS-bytes\r\n--{b}--\r\n",
            b = boundary
        );
        assert_eq!(String::from_utf8(body).unwrap(), expected);
    }
}
