//! The HTTP routes of the backend: `GET /`, `/healthz`, `/limits`,
//! `POST /validate`, `POST /contributions` and `GET /contributions/jobs/{job}`.
//! `/validate` keeps the files of a valid upload, and `/contributions` takes
//! them back with the ticket: the browser sends the files once.
//!
//! The order of the checks, the status codes and the JSON bodies are those of
//! the former Python backend, which used `enacit4r_contrib.api` with
//! `background=True`: a contribution that passes the intake is a job.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::multipart::{MultipartError, MultipartRejection};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Multipart, Request, State};
use axum::http::header::{CONNECTION, CONTENT_LENGTH};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use futures_util::StreamExt;
use serde_json::{Map, Value, json};
use tokio::io::{AsyncWriteExt, BufWriter};
use unicode_normalization::UnicodeNormalization;

use crate::github::{self, Contributor, GitHub, Source, Submission};
use crate::lfs::{self, LfsStore};
use crate::photos::{self, Error, PHOTO_TYPES, Timing, WEB_WIDTHS, is_photo};
use crate::upload::{self, Bundle, BundleError, Issue, Limits};
use crate::validate::{self, REFERENCES_CSV};

/// Requests per client on `/limits`, `/validate` and `/contributions`.
const RATE_LIMIT: (usize, Duration) = (30, Duration::from_secs(60));
/// Contributions per client that pass the intake checks (the library's limit).
const ATTEMPT_LIMIT: (usize, Duration) = (10, Duration::from_secs(3600));
const MAX_CLIENTS: usize = 10_000;
/// The most jobs that wait for the running one (the library's `max_waiting`).
const MAX_WAITING: usize = 5;
/// How long a finished job stays readable (the library's `job_ttl`).
const JOB_TTL: Duration = Duration::from_secs(3600);
/// The pod's /tmp is limited: `/validate` keeps the files of a valid upload
/// for this long, and keeps this many uploads. One more removes the oldest.
const UPLOAD_TTL: Duration = Duration::from_secs(1800);
const MAX_UPLOADS: usize = 2;
/// The permits of the heavy work of the process: the memory budget of a pod
/// of 512 MiB. A check of the validator takes 1 permit: 112 MiB for a CSV at
/// the caps, and more when the issues hold long values (the README has the
/// numbers). The photo conversion of a job takes all of them (up to 418 MiB
/// for one photo at the caps). So two checks run at the same time, or one
/// photo conversion alone. Work without a permit waits: its files are on
/// disk.
const HEAVY_PERMITS: u32 = 2;
/// Starlette's caps on the form fields that are not files.
const MAX_FIELDS: usize = 1000;
const MAX_FIELD_BYTES: usize = 1 << 20;

pub struct Config {
    /// "owner/name" of the data repository.
    pub repo: String,
    /// The branch that holds the reference dataset and takes the pull requests.
    pub base: String,
    pub dataset_path: String,
    pub reviewers: Vec<String>,
    pub max_open: usize,
    pub limits: Limits,
    /// None: `/contributions` answers 503.
    pub github: Option<GitHub>,
    /// None: the upload skips the photos with a warning.
    pub lfs: Option<LfsStore>,
    /// Where the reference dataset is read: raw.githubusercontent.com.
    pub raw_url: String,
    pub dataset_ttl: Duration,
    /// Where each request makes its temporary folder.
    pub tmp: PathBuf,
    /// Decode each photo once for both web versions (512 px from the 1920 px
    /// one). The default decodes once per width, as Pillow did in the former
    /// Python backend.
    pub decode_once: bool,
    /// See `PhotoGate`.
    #[cfg(test)]
    pub photo_gate: Arc<PhotoGate>,
}

/// A hook of the tests: a test that holds `lock` stops each job when it has
/// the permits of its photo conversion, before the conversion. `arrived`
/// counts the jobs that got there.
#[cfg(test)]
#[derive(Default)]
pub struct PhotoGate {
    pub arrived: std::sync::atomic::AtomicUsize,
    pub lock: tokio::sync::RwLock<()>,
}

#[cfg(test)]
impl PhotoGate {
    async fn hold(&self) -> tokio::sync::RwLockReadGuard<'_, ()> {
        self.arrived.fetch_add(1, Ordering::SeqCst);
        self.lock.read().await
    }
}

struct App {
    cfg: Config,
    allow: Vec<String>,
    skip: Vec<String>,
    body_max: u64,
    dataset: Cached,
    references: Cached,
    client: reqwest::Client,
    requests: Window,
    attempts: Window,
    jobs: Arc<Jobs>,
    uploads: Arc<Uploads>,
    /// See `HEAVY_PERMITS`.
    heavy: tokio::sync::Semaphore,
}

/// A file of the base branch, kept for `ttl`. A failed refresh keeps the old
/// copy.
struct Cached {
    url: String,
    ttl: Duration,
    state: tokio::sync::Mutex<Option<(Arc<Vec<u8>>, Instant)>>,
}

impl Cached {
    fn new(url: String, ttl: Duration) -> Self {
        let state = tokio::sync::Mutex::new(None);
        Cached { url, ttl, state }
    }

    async fn get(&self, client: &reqwest::Client) -> Result<Arc<Vec<u8>>, Error> {
        let mut state = self.state.lock().await;
        if let Some((data, at)) = &*state
            && at.elapsed() < self.ttl
        {
            return Ok(data.clone());
        }
        let load = async {
            let r = client.get(&self.url).send().await?.error_for_status()?;
            Ok::<_, reqwest::Error>(r.bytes().await?.to_vec())
        };
        match (load.await, &*state) {
            (Ok(data), _) => {
                let data = Arc::new(data);
                *state = Some((data.clone(), Instant::now()));
                Ok(data)
            }
            (Err(e), Some((old, _))) => {
                eprintln!(
                    "could not refresh {}, keeping the cached copy: {e}",
                    self.url
                );
                Ok(old.clone())
            }
            (Err(e), None) => Err(format!("could not load {}: {e}", self.url).into()),
        }
    }
}

/// A sliding window of requests per client, kept in this process.
struct Window {
    max: usize,
    span: Duration,
    seen: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl Window {
    fn new((max, span): (usize, Duration)) -> Self {
        let seen = Mutex::default();
        Window { max, span, seen }
    }

    /// True when the client is at the limit. If not, and `count` is set, this
    /// request counts.
    fn full(&self, key: &str, count: bool) -> bool {
        let mut seen = self.seen.lock().unwrap();
        let old = |t: &Instant| t.elapsed() >= self.span;
        if seen.len() > MAX_CLIENTS {
            seen.retain(|_, hits| hits.back().is_some_and(|t| !old(t)));
        }
        let hits = seen.entry(key.to_string()).or_default();
        while hits.front().is_some_and(old) {
            hits.pop_front();
        }
        let full = hits.len() >= self.max;
        if count && !full {
            hits.push_back(Instant::now());
        }
        full
    }
}

/// One background submission. `status` and `result` are the status code and
/// the JSON body that the route answered before the jobs.
enum Job {
    Queued,
    Running,
    Done {
        status: u16,
        result: Value,
        ended: Instant,
    },
}

/// The jobs, kept in this process: a restart loses the running and the
/// waiting ones, and their clients then get 404. Replicas do not share them.
struct Jobs {
    table: Mutex<HashMap<String, Job>>,
    /// One job runs at a time.
    slot: tokio::sync::Semaphore,
    ttl: Duration,
}

/// 16 bytes from the random source of the system, in URL-safe base64: the id
/// of a job and the ticket of a kept upload must not be guessable.
fn token() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("the system gives random bytes");
    URL_SAFE_NO_PAD.encode(bytes)
}

/// The files of an upload that `/validate` found valid, kept for
/// `/contributions`. The folder is removed when the entry is dropped.
struct Kept {
    ticket: String,
    dir: tempfile::TempDir,
    bundle: Bundle,
    /// The issues of the intake. The job adds those of the validator.
    issues: Vec<Issue>,
    at: Instant,
}

/// The kept uploads, oldest first, in this process. Replicas do not share
/// them: a ticket that this process does not know gets 409, and the client
/// sends the files again.
struct Uploads {
    kept: Mutex<VecDeque<Kept>>,
    ttl: Duration,
}

impl Uploads {
    fn new(ttl: Duration) -> Arc<Self> {
        let kept = Mutex::default();
        Arc::new(Uploads { kept, ttl })
    }

    /// The kept uploads, without those older than `ttl`.
    fn live(&self) -> MutexGuard<'_, VecDeque<Kept>> {
        let mut kept = self.kept.lock().unwrap();
        kept.retain(|k| k.at.elapsed() < self.ttl);
        kept
    }

    /// Keep an upload and return its ticket. Over the cap, the oldest upload
    /// goes. A task removes the folder at the end of `ttl`, also when no
    /// other request comes.
    fn keep(
        self: &Arc<Self>,
        dir: tempfile::TempDir,
        bundle: Bundle,
        issues: Vec<Issue>,
    ) -> String {
        let ticket = token();
        let entry = Kept {
            ticket: ticket.clone(),
            dir,
            bundle,
            issues,
            at: Instant::now(),
        };
        {
            let mut kept = self.live();
            if kept.len() >= MAX_UPLOADS {
                kept.pop_front();
            }
            kept.push_back(entry);
        }
        let uploads = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(uploads.ttl).await;
            drop(uploads.live());
        });
        ticket
    }

    /// The upload of a ticket, once: None for a ticket that is unknown, used
    /// or too old.
    fn take(&self, ticket: &str) -> Option<Kept> {
        let mut kept = self.live();
        let at = kept.iter().position(|k| k.ticket == ticket)?;
        kept.remove(at)
    }
}

fn failure() -> (u16, Value) {
    let message = "Could not open the review request. Nothing was submitted.";
    (502, json!({"detail": message}))
}

impl Jobs {
    fn new(ttl: Duration) -> Arc<Self> {
        Arc::new(Jobs {
            table: Mutex::default(),
            slot: tokio::sync::Semaphore::new(1),
            ttl,
        })
    }

    /// The table, without the jobs that ended more than `ttl` ago.
    fn live(&self) -> MutexGuard<'_, HashMap<String, Job>> {
        let mut table = self.table.lock().unwrap();
        table.retain(
            |_, job| !matches!(job, Job::Done { ended, .. } if ended.elapsed() >= self.ttl),
        );
        table
    }

    /// Add a job to `table` and run `work` in a task. The job owns `dir`:
    /// the folder is removed when the work ends, also after a panic. Returns
    /// the id of the job.
    fn start(
        self: &Arc<Self>,
        table: &mut HashMap<String, Job>,
        dir: tempfile::TempDir,
        work: impl Future<Output = (u16, Value)> + Send + 'static,
    ) -> String {
        // The result holds the review URL, so the id must not be guessable.
        let id = token();
        table.insert(id.clone(), Job::Queued);
        let (jobs, key) = (self.clone(), id.clone());
        tokio::spawn(async move {
            let set = |job| jobs.table.lock().unwrap().insert(key.clone(), job);
            let permit = jobs.slot.acquire().await;
            set(Job::Running);
            // In a task of its own: a panic ends that task, and this one
            // still removes the folder and gives the slot back.
            let (status, result) = tokio::spawn(work).await.unwrap_or_else(|e| {
                eprintln!("contribution job failed: {e}");
                failure()
            });
            // Before "done": a client that reads "done" finds no folder.
            drop(dir);
            drop(permit);
            let ended = Instant::now();
            set(Job::Done {
                status,
                result,
                ended,
            });
        });
        id
    }

    /// The body of `GET /contributions/jobs/{id}`, or None for a job that is
    /// unknown or too old.
    fn get(&self, id: &str) -> Option<Value> {
        Some(match self.live().get(id)? {
            Job::Queued => json!({"job": id, "state": "queued"}),
            Job::Running => json!({"job": id, "state": "running"}),
            Job::Done { status, result, .. } => {
                json!({"job": id, "state": "done", "status": status, "result": result})
            }
        })
    }
}

pub fn router(cfg: Config) -> Router {
    // Without Git LFS, the upload skips the photos with a warning.
    let owned = |globs: &[&str]| globs.iter().map(|g| g.to_string()).collect();
    let (allow, skip): (Vec<String>, Vec<String>) = match cfg.lfs {
        Some(_) => (validate::allow_photos(), Vec::new()),
        None => (owned(&validate::ALLOW), owned(&validate::SKIP)),
    };
    let folder = match cfg.dataset_path.rsplit_once('/') {
        Some((folder, _)) => format!("{folder}/"),
        None => String::new(),
    };
    let raw = format!(
        "{}/{}/{}",
        cfg.raw_url.trim_end_matches('/'),
        cfg.repo,
        cfg.base
    );
    // The files, plus 1 MiB for the multipart framing and the form fields.
    let body_max = cfg.limits.max_total_bytes + (1 << 20);
    let app = Arc::new(App {
        allow,
        skip,
        body_max,
        dataset: Cached::new(format!("{raw}/{}", cfg.dataset_path), cfg.dataset_ttl),
        references: Cached::new(format!("{raw}/{folder}{REFERENCES_CSV}"), cfg.dataset_ttl),
        client: reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap(),
        requests: Window::new(RATE_LIMIT),
        attempts: Window::new(ATTEMPT_LIMIT),
        jobs: Jobs::new(JOB_TTL),
        uploads: Uploads::new(UPLOAD_TTL),
        heavy: tokio::sync::Semaphore::new(HEAVY_PERMITS as usize),
        cfg,
    });
    Router::new()
        .route("/", get(root))
        .route("/healthz", get(async || Json(json!({"status": "ok"}))))
        .route("/limits", get(limits))
        .route("/validate", post(validate))
        .route("/contributions", post(contribute))
        // Not counted by the request limit: the Submit page polls it.
        .route("/contributions/jobs/{job}", get(job))
        .fallback(async || detail(StatusCode::NOT_FOUND, "Not Found"))
        .method_not_allowed_fallback(async || {
            detail(StatusCode::METHOD_NOT_ALLOWED, "Method Not Allowed")
        })
        // `body_limit` is the limit.
        .layer(DefaultBodyLimit::disable())
        .layer(axum::middleware::from_fn_with_state(
            app.clone(),
            body_limit,
        ))
        .with_state(app)
}

fn detail(status: StatusCode, message: impl Into<Value>) -> Response {
    (status, Json(json!({"detail": message.into()}))).into_response()
}

fn report(issues: &[Issue]) -> Value {
    json!({"valid": !invalid(issues), "issues": issues})
}

fn too_large(app: &App) -> Response {
    let message = format!("Upload too large (max {} bytes)", app.body_max);
    let mut response = detail(StatusCode::PAYLOAD_TOO_LARGE, message);
    // A part of the body can be unread: the connection is not used again.
    let close = axum::http::HeaderValue::from_static("close");
    response.headers_mut().insert(CONNECTION, close);
    response
}

/// 413 to a body over the limit, declared (Content-Length) or not.
///
/// The rest of the body is read and dropped before the answer, up to twice
/// the limit: a client that still sends when the connection closes does not
/// get the answer. The route sees the body up to the limit.
async fn body_limit(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let max = app.body_max;
    let length = request.headers().get(CONTENT_LENGTH);
    let length = length.and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    let over = Arc::new(AtomicBool::new(false));
    let flag = over.clone();
    let (parts, body) = request.into_parts();
    let counted = body.into_data_stream().scan(0u64, move |read, chunk| {
        *read += chunk.as_ref().map_or(0, |c| c.len() as u64);
        if *read > max {
            flag.store(true, Ordering::Relaxed);
        }
        // An empty chunk takes the place of each one over the limit.
        let chunk = chunk.map(|c| if *read > max { Bytes::new() } else { c });
        std::future::ready((*read <= 2 * max).then_some(chunk))
    });
    if length.is_some_and(|n| n > max) {
        counted.for_each(async |_| ()).await;
        return too_large(&app);
    }
    let request = Request::from_parts(parts, Body::from_stream(counted));
    let response = next.run(request).await;
    match over.load(Ordering::Relaxed) {
        true => too_large(&app),
        false => response,
    }
}

/// The last X-Forwarded-For entry (the ingress adds it), else the peer.
fn client_key(headers: &HeaderMap, peer: SocketAddr) -> String {
    let forwarded = headers.get("x-forwarded-for");
    match forwarded
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty())
    {
        Some(list) => list.rsplit(',').next().unwrap_or("").trim().to_string(),
        None => peer.ip().to_string(),
    }
}

/// 429 to a client over the request rate.
fn limited(app: &App, key: &str) -> Option<Response> {
    let message = "Too many requests. Try again later.";
    (app.requests.full(key, true)).then(|| detail(StatusCode::TOO_MANY_REQUESTS, message))
}

async fn root() -> Json<Value> {
    Json(json!({"name": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION")}))
}

type Peer = ConnectInfo<SocketAddr>;

async fn limits(State(app): State<Arc<App>>, peer: Peer, headers: HeaderMap) -> Response {
    if let Some(r) = limited(&app, &client_key(&headers, peer.0)) {
        return r;
    }
    let l = app.cfg.limits;
    Json(json!({
        "max_files": l.max_files,
        "max_file_bytes": l.max_file_bytes,
        "max_total_bytes": l.max_total_bytes,
    }))
    .into_response()
}

/// The form fields that are not files, each `files` part spooled to a file in
/// `dir`, and the reason to refuse the upload, if any.
struct Form {
    fields: HashMap<String, String>,
    parts: Vec<(String, PathBuf)>,
    refused: Option<String>,
}

/// Read the form. A part over a cap is counted, not written: the request is
/// read to its end, so the client gets the answer, and the contributor fields
/// are checked first, as the former Python backend did.
async fn spool(
    app: &App,
    form: Result<Multipart, MultipartRejection>,
    dir: &Path,
) -> Result<Form, Response> {
    let limits = app.cfg.limits;
    let mut out = Form {
        fields: HashMap::new(),
        parts: Vec::new(),
        refused: None,
    };
    // A body that is not multipart is an empty form.
    let Ok(mut form) = form else { return Ok(out) };
    let bad = |e: MultipartError| detail(StatusCode::BAD_REQUEST, e.body_text());
    let refuse = |m: String| detail(StatusCode::BAD_REQUEST, m);
    let io = |e: std::io::Error| detail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    let (mut files, mut fields, mut total) = (0, 0, 0u64);
    while let Some(mut field) = form.next_field().await.map_err(bad)? {
        let key = field.name().unwrap_or_default().to_string();
        let Some(name) = field.file_name().map(str::to_string) else {
            fields += 1;
            if fields > MAX_FIELDS {
                let m = format!("Too many fields. Maximum number of fields is {MAX_FIELDS}.");
                return Err(refuse(m));
            }
            let mut text = Vec::new();
            while let Some(chunk) = field.chunk().await.map_err(bad)? {
                text.extend_from_slice(&chunk);
                if text.len() > MAX_FIELD_BYTES {
                    return Err(refuse("Part exceeded maximum size of 1024KB.".into()));
                }
            }
            if key == "files" {
                let m = "Field 'files' must hold file uploads";
                out.refused.get_or_insert(m.into());
            }
            out.fields
                .insert(key, String::from_utf8_lossy(&text).into());
            continue;
        };
        files += 1;
        if files > limits.max_files {
            let n = limits.max_files;
            return Err(refuse(format!(
                "Too many files. Maximum number of files is {n}."
            )));
        }
        // A part over a cap, a part after a refusal and a file under another
        // field name are read and dropped.
        let keep = key == "files" && out.refused.is_none();
        let path = dir.join(format!("part-{}", out.parts.len()));
        let mut file = None;
        if keep {
            let f = tokio::fs::File::create(&path).await.map_err(io)?;
            file = Some(BufWriter::with_capacity(1 << 20, f));
        }
        let mut size = 0u64;
        while let Some(chunk) = field.chunk().await.map_err(bad)? {
            size += chunk.len() as u64;
            if size > limits.max_file_bytes || total + size > limits.max_total_bytes {
                file = None;
            }
            if let Some(f) = &mut file {
                f.write_all(&chunk).await.map_err(io)?;
            }
        }
        if !keep {
            continue;
        }
        total += size;
        match file {
            Some(mut f) => {
                f.flush().await.map_err(io)?;
                out.parts.push((name, path));
            }
            None if size > limits.max_file_bytes => {
                let max = limits.max_file_bytes;
                out.refused = Some(format!("File too large: {name} (max {max} bytes)"));
            }
            None => {
                let max = limits.max_total_bytes;
                out.refused = Some(format!("Upload too large (max {max} bytes)"));
            }
        }
    }
    Ok(out)
}

/// The bundle and the intake issues of a spooled form.
async fn intake(app: &Arc<App>, form: Form, dir: &Path) -> Result<(Bundle, Vec<Issue>), Response> {
    let refuse = |m: String| detail(StatusCode::BAD_REQUEST, m);
    if let Some(m) = form.refused {
        return Err(refuse(m));
    }
    let (app, dir) = (app.clone(), dir.to_path_buf());
    let ignore_case = app.cfg.lfs.is_some();
    let read = move || {
        let limits = app.cfg.limits;
        upload::read_upload(form.parts, &app.allow, &app.skip, ignore_case, limits, &dir)
    };
    let read = tokio::task::spawn_blocking(read).await;
    read.expect("read_upload panicked")
        .map_err(|BundleError(m)| refuse(m))
}

/// The issues of the validator, with the reference dataset of the base branch.
/// A check takes one permit of `HEAVY_PERMITS`, and waits here for it.
async fn check(app: &App, bundle: &Bundle) -> Result<Vec<Issue>, Error> {
    let _permit = app.heavy.acquire().await?;
    let references = app.references.get(&app.client).await?;
    let dataset = app.dataset.get(&app.client).await?;
    let bundle = bundle.clone();
    let run = move || validate::check_submission(&bundle, &dataset, Some(&references));
    Ok(tokio::task::spawn_blocking(run).await??)
}

/// The folder of one request, removed when the request ends, or when its job
/// ends.
fn request_dir(app: &App) -> Result<tempfile::TempDir, Response> {
    let mut dir = tempfile::Builder::new();
    let dir = dir.prefix("contrib-").tempdir_in(&app.cfg.tmp);
    dir.map_err(|e| {
        eprintln!("no temporary folder: {e}");
        detail(StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error")
    })
}

async fn validate(
    State(app): State<Arc<App>>,
    peer: Peer,
    headers: HeaderMap,
    form: Result<Multipart, MultipartRejection>,
) -> Response {
    if let Some(r) = limited(&app, &client_key(&headers, peer.0)) {
        return r;
    }
    let dir = match request_dir(&app) {
        Ok(dir) => dir,
        Err(r) => return r,
    };
    let read = match spool(&app, form, dir.path()).await {
        Ok(form) => intake(&app, form, dir.path()).await,
        Err(r) => Err(r),
    };
    let (bundle, mut issues) = match read {
        Ok(read) => read,
        Err(r) => return r,
    };
    let intake = issues.len();
    if !bundle.is_empty() {
        match check(&app, &bundle).await {
            Ok(found) => issues.extend(found),
            Err(e) => {
                eprintln!("validator failed: {e}");
                let message = "The files cannot be checked now. Try again later.";
                return detail(StatusCode::SERVICE_UNAVAILABLE, message);
            }
        }
    }
    let mut body = report(&issues);
    if !invalid(&issues) {
        // The job of the contribution does the validator again.
        issues.truncate(intake);
        body["upload"] = json!(app.uploads.keep(dir, bundle, issues));
    }
    Json(body).into_response()
}

async fn contribute(
    State(app): State<Arc<App>>,
    peer: Peer,
    headers: HeaderMap,
    form: Result<Multipart, MultipartRejection>,
) -> Response {
    let key = client_key(&headers, peer.0);
    if let Some(r) = limited(&app, &key) {
        return r;
    }
    if app.cfg.github.is_none() {
        let message = "Contributions are not open yet";
        return detail(StatusCode::SERVICE_UNAVAILABLE, message);
    }
    let too_many = || {
        let message = "Too many contributions from you. Try again later.";
        detail(StatusCode::TOO_MANY_REQUESTS, message)
    };
    if app.attempts.full(&key, false) {
        return too_many();
    }
    let dir = match request_dir(&app) {
        Ok(dir) => dir,
        Err(r) => return r,
    };
    let mut form = match spool(&app, form, dir.path()).await {
        Ok(form) => form,
        Err(r) => return r,
    };
    let ticket = form.fields.remove("upload");
    let person = match contributor(std::mem::take(&mut form.fields)) {
        Ok(p) => p,
        Err(errors) => return detail(StatusCode::UNPROCESSABLE_ENTITY, errors),
    };
    // With a ticket, the files are those that `/validate` kept. The ticket
    // is used here, after the checks of the contributor: from here on, each
    // refusal removes the files.
    let (dir, bundle, issues) = match ticket {
        None => match intake(&app, form, dir.path()).await {
            Ok((bundle, issues)) => (dir, bundle, issues),
            Err(r) => return r,
        },
        Some(_) if !form.parts.is_empty() || form.refused.is_some() => {
            let message = "Send 'upload' or 'files', not both";
            return detail(StatusCode::BAD_REQUEST, message);
        }
        Some(ticket) => match app.uploads.take(&ticket) {
            Some(kept) => (kept.dir, kept.bundle, kept.issues),
            None => {
                let message = "The checked files are no longer on the server. Send them again.";
                return detail(StatusCode::CONFLICT, message);
            }
        },
    };
    if invalid(&issues) {
        return (StatusCode::UNPROCESSABLE_ENTITY, Json(report(&issues))).into_response();
    }
    let id = {
        // One lock, and no await, from the checks to the new job: parallel
        // requests passed the first check of the attempts.
        let mut table = app.jobs.live();
        if app.attempts.full(&key, false) {
            return too_many();
        }
        let open = table.values().filter(|j| !matches!(j, Job::Done { .. }));
        if open.count() > MAX_WAITING {
            // The folder goes with this request. The attempt does not count.
            let message = "Too many submissions wait on the server. Try again later.";
            return detail(StatusCode::TOO_MANY_REQUESTS, message);
        }
        app.attempts.full(&key, true);
        let folder = dir.path().to_path_buf();
        let work = outcome(app.clone(), bundle, person, issues, folder);
        app.jobs.start(&mut table, dir, work)
    };
    let body = json!({"job": id, "state": "queued"});
    (StatusCode::ACCEPTED, Json(body)).into_response()
}

fn invalid(issues: &[Issue]) -> bool {
    issues.iter().any(|i| i.severity == "error")
}

/// The work of a job: the validator, the review queue, then the submission.
/// Returns the status code and the JSON body of the answer.
async fn outcome(
    app: Arc<App>,
    bundle: Bundle,
    person: Contributor,
    mut issues: Vec<Issue>,
    dir: PathBuf,
) -> (u16, Value) {
    let opened = async {
        let gh = app.cfg.github.as_ref().ok_or("no GitHub credentials")?;
        issues.extend(check(&app, &bundle).await?);
        if invalid(&issues) {
            return Ok((422, report(&issues)));
        }
        if gh.count_open().await? >= app.cfg.max_open {
            let message = "Too many contributions wait for review. Try again later.";
            return Ok((429, json!({"detail": message})));
        }
        let (id, url) = submit(&app, gh, bundle, &person, &issues, &dir).await?;
        let mut body = report(&issues);
        body["id"] = json!(id);
        body["url"] = json!(url);
        Ok::<_, Error>((201, body))
    };
    opened.await.unwrap_or_else(|e| {
        eprintln!("contribution submit failed: {e}");
        failure()
    })
}

async fn job(
    State(app): State<Arc<App>>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    match app.jobs.get(&id) {
        Some(body) => Json(body).into_response(),
        None => detail(StatusCode::NOT_FOUND, "No such job"),
    }
}

/// With Git LFS: the web versions, then each photo to the LFS server. Then
/// the branch, the commit and the pull request. Returns the id and the URL
/// of the pull request.
async fn submit(
    app: &App,
    gh: &GitHub,
    bundle: Bundle,
    person: &Contributor,
    issues: &[Issue],
    dir: &Path,
) -> Result<(String, String), Error> {
    let cfg = &app.cfg;
    let start = Instant::now();
    let mut photos = Duration::ZERO;
    let (bundle, patterns) = match &cfg.lfs {
        None => (bundle, Vec::new()),
        Some(_) => {
            // The LFS patterns are those of the base branch.
            let text = gh.get_file(Some(&cfg.base), ".gitattributes").await?;
            let text = text.ok_or("the base branch has no .gitattributes")?;
            let patterns = lfs::patterns(&String::from_utf8(text)?);
            let (d, once) = (dir.to_path_buf(), cfg.decode_once);
            let web = move || with_web_versions(bundle, &d, once);
            // Every permit: no check runs beside the conversion. The job
            // holds no permit here (its check is done), so it cannot block
            // itself.
            let alone = app.heavy.acquire_many(HEAVY_PERMITS).await?;
            #[cfg(test)]
            let held = cfg.photo_gate.hold().await;
            let (bundle, timing) = tokio::task::spawn_blocking(web).await??;
            #[cfg(test)]
            drop(held);
            drop(alone);
            photos = start.elapsed();
            eprintln!("timing: photos {photos:?} ({timing:?})");
            // A photo that no pattern tracks must not go into git as a file.
            let folder = github::FOLDER;
            for (p, _) in &bundle {
                if is_photo(p) && !lfs::tracked(&format!("{folder}/id/{p}"), &patterns) {
                    return Err(format!("no LFS pattern of .gitattributes tracks {p}").into());
                }
            }
            (bundle, patterns)
        }
    };
    let id = format!(
        "{}-{}-{:06x}",
        today(),
        slug(&person.name),
        fastrand::u32(..1 << 24)
    );
    let path = |p: String| format!("{}/{id}/{p}", github::FOLDER);
    let files: Vec<(String, Source)> = match &cfg.lfs {
        None => bundle
            .into_iter()
            .map(|(p, local)| (path(p), Source::File(local)))
            .collect(),
        Some(store) => {
            let files = bundle.into_iter().map(|(p, l)| (path(p), l)).collect();
            let stored = store.store(files, &patterns).await?;
            let sources = stored.into_iter().map(|(p, data)| (p, Source::Bytes(data)));
            sources.collect()
        }
    };
    let stored = start.elapsed() - photos;
    let submission = Submission {
        base: &cfg.base,
        id: &id,
        files,
        deletions: &[],
        contributor: person,
        reviewers: &cfg.reviewers,
        issues,
    };
    let pull = gh.submit(submission).await?;
    eprintln!(
        "timing: hash+lfs {stored:?}, github {:?}",
        start.elapsed() - photos - stored
    );
    Ok((id, pull.url))
}

/// The bundle with each photo extension in lower case and its web versions
/// beside it. One photo at a time: its web versions go to disk before the
/// next one is decoded.
fn with_web_versions(bundle: Bundle, dir: &Path, once: bool) -> Result<(Bundle, Timing), Error> {
    let mut out = Vec::new();
    let mut t = Timing::default();
    for (path, local) in bundle {
        let (base, ext) = path.rsplit_once('.').unwrap_or((&path, ""));
        let ext = ext.to_lowercase();
        if !is_photo(&path) || !PHOTO_TYPES.contains(&ext.as_str()) {
            out.push((path, local));
            continue;
        }
        let mut webs = Vec::new();
        if once {
            let start = Instant::now();
            let decoded = photos::decode(&local, WEB_WIDTHS[1])?;
            t.decode += start.elapsed();
            let large = photos::shrink(decoded, WEB_WIDTHS[1], &mut t);
            let small = photos::shrink(large.clone(), WEB_WIDTHS[0], &mut t);
            webs.push((WEB_WIDTHS[0], photos::encode(&small, &mut t)));
            webs.push((WEB_WIDTHS[1], photos::encode(&large, &mut t)));
        } else {
            for w in WEB_WIDTHS {
                webs.push((w, photos::web_version(&local, w, &mut t)?));
            }
        }
        let base = base.to_string();
        out.push((format!("{base}.{ext}"), local));
        for (w, data) in webs {
            let file = tempfile::NamedTempFile::new_in(dir)?;
            std::fs::write(file.path(), data)?;
            out.push((
                format!("{base}-{w}.webp"),
                file.keep().map_err(|e| e.error)?.1,
            ));
        }
    }
    Ok((out, t))
}

// ---- The contributor ----

const ONE_LINE: &str = r"^[^\r\n]+$";
const EMAIL: &str = r"^[^@\s]+@[^@\s]+\.[^@\s]+$";
const ORCID: &str = r"^\d{4}-\d{4}-\d{4}-\d{3}[\dX]$";

fn one_line(v: &str) -> bool {
    !v.is_empty() && !v.contains(['\r', '\n'])
}

fn email(v: &str) -> bool {
    let Some((local, domain)) = v.split_once('@') else {
        return false;
    };
    // A dot with at least one character on each side.
    let domain: Vec<char> = domain.chars().collect();
    let dot = domain.len() >= 3 && domain[1..domain.len() - 1].contains(&'.');
    !local.is_empty() && dot && !domain.contains(&'@') && !v.contains(char::is_whitespace)
}

fn orcid(v: &str) -> bool {
    let b = v.as_bytes();
    b.len() == 19
        && b.iter().enumerate().all(|(i, c)| match i {
            4 | 9 | 14 => *c == b'-',
            18 => c.is_ascii_digit() || *c == b'X',
            _ => c.is_ascii_digit(),
        })
}

type Pattern = (&'static str, fn(&str) -> bool);
/// `enacit4r_contrib.pipeline.Contributor`: name, required, minimum and
/// maximum length in characters, pattern.
const FIELDS: [(&str, bool, usize, usize, Option<Pattern>); 5] = [
    ("name", true, 1, 200, Some((ONE_LINE, one_line))),
    ("email", true, 3, 254, Some((EMAIL, email))),
    ("institution", true, 1, 200, Some((ONE_LINE, one_line))),
    ("orcid", false, 0, usize::MAX, Some((ORCID, orcid))),
    ("note", false, 0, 2000, None),
];

/// The contributor of the form: the fields of the Submit page, or one JSON
/// field `contributor`. `Err` is the `detail` of the 422 answer: a text, or
/// the error list that pydantic gives (`type`, `loc`, `msg`, `input`, `ctx`).
fn contributor(mut fields: HashMap<String, String>) -> Result<Contributor, Value> {
    let mut values: Map<String, Value> = match fields.get("contributor") {
        Some(raw) => match serde_json::from_str(raw) {
            Ok(Value::Object(values)) => values,
            Ok(_) => return Err("Field 'contributor' must hold a JSON object".into()),
            Err(e) => return Err(e.to_string().into()),
        },
        None => FIELDS
            .iter()
            .filter_map(|f| Some((f.0.to_string(), fields.remove(f.0)?.into())))
            .collect(),
    };
    // A blank optional field is absent.
    values.retain(|k, v| {
        let blank = v.as_str().is_some_and(|s| s.trim().is_empty());
        let field = FIELDS.iter().find(|f| f.0 == k);
        field.is_some_and(|f| !v.is_null() && (f.1 || !blank))
    });
    let mut errors = Vec::new();
    let mut clean: HashMap<&str, String> = HashMap::new();
    for (key, required, min, max, pattern) in FIELDS {
        let mut error = |kind: &str, msg: String, input: Value, ctx: Value| {
            let mut e = json!({"type": kind, "loc": [key], "msg": msg, "input": input});
            if !ctx.is_null() {
                e["ctx"] = ctx;
            }
            errors.push(e);
        };
        let s = |n: usize| if n == 1 { "" } else { "s" };
        let input = values.get(key).cloned();
        let text = match &input {
            None if required => {
                let all = Value::Object(values.clone());
                error("missing", "Field required".into(), all, Value::Null);
                continue;
            }
            None => continue,
            Some(Value::String(text)) => text.trim(),
            Some(other) => {
                let msg = "Input should be a valid string".into();
                error("string_type", msg, other.clone(), Value::Null);
                continue;
            }
        };
        let (length, input) = (text.chars().count(), input.clone().unwrap());
        if length < min {
            let msg = format!("String should have at least {min} character{}", s(min));
            error("string_too_short", msg, input, json!({"min_length": min}));
        } else if length > max {
            let msg = format!("String should have at most {max} character{}", s(max));
            error("string_too_long", msg, input, json!({"max_length": max}));
        } else if let Some((regex, matches)) = pattern
            && !matches(text)
        {
            let msg = format!("String should match pattern '{regex}'");
            let ctx = json!({"pattern": regex});
            error("string_pattern_mismatch", msg, input, ctx);
        } else {
            clean.insert(key, text.to_string());
        }
    }
    if !errors.is_empty() {
        return Err(errors.into());
    }
    Ok(Contributor {
        name: clean.remove("name").unwrap(),
        email: clean.remove("email").unwrap(),
        institution: clean.remove("institution").unwrap(),
        orcid: clean.remove("orcid"),
        note: clean.remove("note"),
    })
}

/// `sinks.slug`: ASCII, lower case, dashes, 40 characters at most.
fn slug(value: &str) -> String {
    let ascii: String = value
        .nfkd()
        .filter(char::is_ascii)
        .collect::<String>()
        .to_lowercase();
    let mut out = String::new();
    for c in ascii.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let cut: String = out.trim_matches('-').chars().take(40).collect();
    let cut = cut.trim_matches('-');
    if cut.is_empty() {
        "contribution".into()
    } else {
        cut.into()
    }
}

/// Today's UTC date as YYYY-MM-DD (days to civil date, H. Hinnant).
fn today() -> String {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        / 86_400;
    civil(days)
}

fn civil(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests;
