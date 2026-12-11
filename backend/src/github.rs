//! The GitHub side of a contribution: one branch, one commit and one pull
//! request on the data repository, with the GitHub REST API.
//!
//! A port of `enacit4r_contrib` 0.8.1: `github.GitHubRepo` (the parts that a
//! submission needs), `sinks.GitHubPRSink` and `trailers`. The retry rules are
//! those of githubkit, plus a retry when the connection fails.
//!
//! A text file goes inside a tree request (`content`), in batches of
//! `MAX_TREE_BYTES`. Only a file that is not UTF-8 needs a blob request.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{RSA_PKCS1_SHA256, RsaKeyPair};
use axum::body::Bytes;
use base64::Engine;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderMap};
use reqwest::{Method, StatusCode, Url};
use serde_json::{Value, json};

use crate::photos::Error;
use crate::upload::Issue;

const DEFAULT_API_URL: &str = "https://api.github.com";
/// Text of the files sent inside one tree request. GitHub limits the requests
/// that create content (about 80 per minute), so a request per file does not
/// scale.
pub const MAX_TREE_BYTES: usize = 2 << 20;
pub const FOLDER: &str = "submissions";
pub const BRANCH_PREFIX: &str = "contrib/";
pub const TITLE: &str = "Data contribution";
const PAGE_SIZE: usize = 100;
/// githubkit: 3 retries after a server error, 1 after a rate limit.
const SERVER_RETRIES: u32 = 3;
const RATE_LIMIT_RETRIES: u32 = 1;
/// A rate limit that asks for a longer wait is an error: the request of a
/// contributor does not wait for an hour.
const MAX_WAIT_SECS: u64 = 60;

/// The API base URL: `GITHUB_API_URL`, or api.github.com.
pub fn api_url() -> String {
    std::env::var("GITHUB_API_URL").unwrap_or_else(|_| DEFAULT_API_URL.into())
}

/// An answer of GitHub with an error status.
#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "GitHub answered {}: {}", self.status, self.message)
    }
}

impl std::error::Error for ApiError {}

/// The credentials of a GitHub App installation.
pub struct AppAuth {
    pub app_id: String,
    /// The PEM text. A literal `\n` counts as a line break (env vars).
    pub private_key: String,
    pub installation_id: u64,
}

enum Auth {
    Token(String),
    App {
        app_id: String,
        key: RsaKeyPair,
        installation_id: u64,
    },
}

pub struct Contributor {
    pub name: String,
    pub email: String,
    pub institution: String,
    pub orcid: Option<String>,
    pub note: Option<String>,
}

/// The content of a file, or the file that holds it. A file on disk is read
/// when its turn comes.
pub enum Source {
    Bytes(Vec<u8>),
    File(PathBuf),
}

pub struct Submission<'a> {
    /// The branch that the pull request targets.
    pub base: &'a str,
    /// `<date>-<slug of the name>-<6 hex digits>`, as `GitHubPRSink` makes it.
    pub id: &'a str,
    /// Repository path -> content, in the order of the commit. The pull
    /// request lists each path without its `submissions/<id>/` prefix.
    pub files: Vec<(String, Source)>,
    /// Repository paths that the commit removes.
    pub deletions: &'a [String],
    pub contributor: &'a Contributor,
    /// GitHub logins. A failure to ask them is logged, not returned.
    pub reviewers: &'a [String],
    /// The issues of the report: the warnings go in the pull request body.
    pub issues: &'a [Issue],
}

#[derive(Debug, PartialEq)]
pub struct PullRef {
    pub number: u64,
    pub url: String,
}

pub struct GitHub {
    owner: String,
    name: String,
    api: Url,
    auth: Auth,
    client: reqwest::Client,
    /// The installation token and the time (epoch seconds) it stops being used.
    installation: tokio::sync::Mutex<Option<(String, u64)>>,
    /// The length of one second of wait before a retry. The tests shorten it.
    pub second: Duration,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Epoch seconds of `2016-07-11T22:14:10Z`, the format of `expires_at`.
fn epoch(text: &str) -> Option<u64> {
    let b = text.as_bytes();
    if b.len() != 20 || [b[4], b[7], b[10], b[13], b[16], b[19]] != *b"--T::Z" {
        return None;
    }
    let n = |r: std::ops::Range<usize>| text.get(r)?.parse::<u64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    if y < 1970 || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days from 1970-01-01, with the year starting in March.
    let y = if m <= 2 { y - 1 } else { y };
    let day_of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + day_of_year - 719_468;
    Some(days * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?)
}

/// The DER bytes of a PEM text: PKCS#1 (the format GitHub gives) or PKCS#8.
fn rsa_key(pem: &str) -> Result<RsaKeyPair, Error> {
    let body: String = pem
        .replace("\\n", "\n")
        .lines()
        .map(str::trim)
        .filter(|l| !l.starts_with("-----"))
        .collect();
    let der = STANDARD.decode(body)?;
    RsaKeyPair::from_der(&der)
        .or_else(|_| RsaKeyPair::from_pkcs8(&der))
        .map_err(|e| format!("the GitHub App private key is not an RSA key: {e}").into())
}

/// The JSON Web Token of the App, as githubkit makes it: issued one minute
/// ago, valid ten minutes.
fn jwt(app_id: &str, key: &RsaKeyPair) -> Result<String, Error> {
    let issued = now() - 60;
    let part = |v: Value| URL_SAFE_NO_PAD.encode(v.to_string());
    let text = format!(
        "{}.{}",
        part(json!({"alg": "RS256", "typ": "JWT"})),
        part(json!({"iss": app_id, "iat": issued, "exp": issued + 600}))
    );
    let mut signature = vec![0; key.public_modulus_len()];
    key.sign(
        &RSA_PKCS1_SHA256,
        &SystemRandom::new(),
        text.as_bytes(),
        &mut signature,
    )
    .map_err(|_| "could not sign the GitHub App token")?;
    Ok(format!("{text}.{}", URL_SAFE_NO_PAD.encode(signature)))
}

/// The seconds to wait when the answer is a rate limit, as githubkit reads it.
/// One more case than githubkit: the "secondary rate" message without the
/// `x-ratelimit-remaining: 0` header.
fn rate_limit_wait(status: StatusCode, headers: &HeaderMap, data: &Value) -> Option<u64> {
    if status != StatusCode::FORBIDDEN && status != StatusCode::TOO_MANY_REQUESTS {
        return None;
    }
    let header = |k: &str| headers.get(k).and_then(|v| v.to_str().ok());
    if let Some(v) = header("retry-after") {
        return Some(v.trim().parse().unwrap_or(60));
    }
    if header("x-ratelimit-remaining") == Some("0") {
        let reset = header("x-ratelimit-reset").and_then(|v| v.parse::<u64>().ok());
        return Some(reset.map_or(60, |r| r.saturating_sub(now())));
    }
    let message = data["message"].as_str().unwrap_or("");
    message.contains("secondary rate").then_some(60)
}

fn one_line(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `trailers.build_commit_message`: the title, then who submitted.
pub fn commit_message(title: &str, c: &Contributor) -> String {
    let name = one_line(&c.name.replace(['<', '>'], ""));
    let trailers = [
        ("Submitted-by", format!("{name} <{}>", one_line(&c.email))),
        ("Institution", one_line(&c.institution)),
        ("ORCID", one_line(c.orcid.as_deref().unwrap_or(""))),
    ];
    let lines: Vec<String> = trailers
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| format!("{k}: {v}"))
        .collect();
    if lines.is_empty() {
        return one_line(title);
    }
    format!("{}\n\n{}", one_line(title), lines.join("\n"))
}

/// The lines of `text`, as Python's `str.splitlines` cuts them.
fn split_lines(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n");
    let breaks = [
        '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
    ];
    let mut lines: Vec<String> = text.split(breaks).map(String::from).collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    lines
}

/// `sinks.build_pr_body`.
pub fn pr_body(c: &Contributor, paths: &[String], issues: &[Issue]) -> String {
    let mut lines = vec![
        "## Contributor".to_string(),
        String::new(),
        format!("- Name: {}", c.name),
        format!("- Email: {}", c.email),
        format!("- Institution: {}", c.institution),
    ];
    if let Some(orcid) = c.orcid.as_deref().filter(|o| !o.is_empty()) {
        lines.push(format!("- ORCID: {orcid}"));
    }
    if let Some(note) = c.note.as_deref().filter(|n| !n.is_empty()) {
        lines.push(String::new());
        lines.extend(split_lines(note).iter().map(|l| format!("> {l}")));
    }
    lines.push(String::new());
    lines.push(format!(
        "<details><summary>Files ({})</summary>",
        paths.len()
    ));
    lines.push(String::new());
    lines.extend(paths.iter().map(|p| format!("- `{p}`")));
    lines.extend([String::new(), "</details>".to_string()]);
    let warnings: Vec<&Issue> = issues.iter().filter(|i| i.severity == "warning").collect();
    if !warnings.is_empty() {
        lines.extend([String::new(), "## Warnings".to_string(), String::new()]);
        for w in warnings {
            let place = [
                ("file", w.file.clone()),
                ("row", w.row.map(|r| r.to_string())),
                ("column", w.column.clone()),
            ];
            let place: Vec<String> = place
                .into_iter()
                .filter_map(|(label, value)| Some(format!("{label} {}", value?)))
                .collect();
            lines.push(match place.is_empty() {
                true => format!("- {}", w.message),
                false => format!("- {} ({})", w.message, place.join(", ")),
            });
        }
    }
    lines.extend([String::new(), "Checked by enacit4r-contrib".to_string()]);
    // A zero-width space after a word-initial "@" stops GitHub from pinging
    // anyone. An "@" inside an email address stays.
    let mut out = String::new();
    let mut previous = ' ';
    for ch in lines.join("\n").chars() {
        out.push(ch);
        if ch == '@' && !(previous.is_ascii_alphanumeric() || previous == '_' || previous == '.') {
            out.push('\u{200b}');
        }
        previous = ch;
    }
    out
}

fn sha(data: &Value) -> Result<String, Error> {
    match data["sha"].as_str() {
        Some(s) => Ok(s.to_string()),
        None => Err("the GitHub answer has no sha".into()),
    }
}

impl GitHub {
    /// `repo` is "owner/name". The App credentials win over the token, as in
    /// `GitHubRepo`. `api_url` is `api_url()` outside the tests.
    pub fn new(
        repo: &str,
        token: Option<&str>,
        app: Option<AppAuth>,
        api_url: &str,
    ) -> Result<Self, Error> {
        let (owner, name) = match repo.split_once('/') {
            Some((o, n)) if !o.is_empty() && !n.is_empty() && !n.contains('/') => (o, n),
            _ => return Err(format!("repo must be 'owner/name', got {repo:?}").into()),
        };
        let auth = match (app, token.filter(|t| !t.is_empty())) {
            (Some(a), _) => Auth::App {
                key: rsa_key(&a.private_key)?,
                app_id: a.app_id,
                installation_id: a.installation_id,
            },
            (None, Some(t)) => Auth::Token(t.to_string()),
            (None, None) => return Err("give a token or the GitHub App credentials".into()),
        };
        let api = Url::parse(api_url)?;
        if api.cannot_be_a_base() {
            return Err(format!("not an API base URL: {api_url:?}").into());
        }
        Ok(GitHub {
            owner: owner.to_string(),
            name: name.to_string(),
            api,
            auth,
            // GitHub refuses a request without a User-Agent.
            client: reqwest::Client::builder()
                .user_agent("eesd-import")
                .timeout(Duration::from_secs(30))
                .build()?,
            installation: tokio::sync::Mutex::new(None),
            second: Duration::from_secs(1),
        })
    }

    fn url(&self, path: &[&str]) -> Url {
        let mut url = self.api.clone();
        // Each part of a path is escaped, the slashes between them stay.
        url.path_segments_mut()
            .expect("checked in new")
            .pop_if_empty()
            .extend(path.iter().flat_map(|p| p.split('/')));
        url
    }

    /// One request, sent again after a connection error, a server error or a
    /// rate limit. Any other answer comes back, whatever its status.
    async fn raw(
        &self,
        method: &Method,
        url: &Url,
        authorization: &str,
        body: Option<Bytes>,
    ) -> Result<(StatusCode, Value), Error> {
        let mut retries = 0u32;
        loop {
            let mut request = self
                .client
                .request(method.clone(), url.clone())
                .header(AUTHORIZATION, authorization)
                .header(ACCEPT, "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28");
            if let Some(b) = &body {
                request = request
                    .header(CONTENT_TYPE, "application/json")
                    .body(b.clone());
            }
            let backoff = u64::from((retries + 1).pow(2)); // 1, 4, 9 seconds
            let (wait, why) = match request.send().await {
                // The request did not reach GitHub: it is safe to send again.
                Err(e) if e.is_connect() && retries < SERVER_RETRIES => (backoff, e.to_string()),
                Err(e) => return Err(e.into()),
                Ok(response) => {
                    let status = response.status();
                    let headers = response.headers().clone();
                    let data = serde_json::from_slice(&response.bytes().await?).unwrap_or_default();
                    let wait = if status.is_server_error() {
                        (retries < SERVER_RETRIES).then_some(backoff)
                    } else {
                        rate_limit_wait(status, &headers, &data)
                            .filter(|w| retries < RATE_LIMIT_RETRIES && *w <= MAX_WAIT_SECS)
                    };
                    match wait {
                        Some(w) => (w, status.to_string()),
                        None => return Ok((status, data)),
                    }
                }
            };
            eprintln!(
                "github: {method} {} gave {why}, retry in {wait} s",
                url.path()
            );
            tokio::time::sleep(self.second.saturating_mul(wait as u32)).await;
            retries += 1;
        }
    }

    /// The `Authorization` header. For an App: the installation token, asked
    /// with a signed token and kept until one minute before it expires.
    async fn authorization(&self) -> Result<String, Error> {
        let (app_id, key, installation_id) = match &self.auth {
            Auth::Token(t) => return Ok(format!("token {t}")),
            Auth::App {
                app_id,
                key,
                installation_id,
            } => (app_id, key, installation_id),
        };
        let mut kept = self.installation.lock().await;
        if let Some((token, _)) = kept.as_ref().filter(|(_, until)| now() < *until) {
            return Ok(format!("token {token}"));
        }
        let url = self.url(&[
            "app",
            "installations",
            &installation_id.to_string(),
            "access_tokens",
        ]);
        let bearer = format!("Bearer {}", jwt(app_id, key)?);
        let (status, data) = self.raw(&Method::POST, &url, &bearer, None).await?;
        let token = match data["token"].as_str() {
            Some(t) if status.is_success() => t.to_string(),
            _ => return Err(api_error(status, &data).into()),
        };
        let expires = data["expires_at"].as_str().and_then(epoch).unwrap_or(0);
        *kept = Some((token.clone(), expires.saturating_sub(60)));
        Ok(format!("token {token}"))
    }

    /// A request on the repository. The answer comes back with its status.
    async fn send(
        &self,
        method: Method,
        path: &[&str],
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<(StatusCode, Value), Error> {
        let mut url = self.url(&[&["repos", &self.owner, &self.name], path].concat());
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        // The body is serialized once. The JSON value is freed before the
        // request: only its bytes stay in memory.
        let body = match body {
            Some(v) => Some(Bytes::from(serde_json::to_vec(&v)?)),
            None => None,
        };
        let authorization = self.authorization().await?;
        self.raw(&method, &url, &authorization, body).await
    }

    /// `send`, with an error status as an `ApiError`.
    async fn call(
        &self,
        method: Method,
        path: &[&str],
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Value, Error> {
        let (status, data) = self.send(method, path, query, body).await?;
        if status.is_success() {
            return Ok(data);
        }
        Err(api_error(status, &data).into())
    }

    /// The file's bytes at `git_ref` (None: the default branch). None when
    /// the file does not exist. A folder is an error.
    pub async fn get_file(
        &self,
        git_ref: Option<&str>,
        path: &str,
    ) -> Result<Option<Vec<u8>>, Error> {
        let query: Vec<(&str, &str)> = git_ref.iter().map(|r| ("ref", *r)).collect();
        let (status, data) = self
            .send(Method::GET, &["contents", path], &query, None)
            .await?;
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            return Err(api_error(status, &data).into());
        }
        if data.is_array() || data["type"] == "dir" {
            return Err(format!("{path} is a folder").into());
        }
        let mut content = data["content"].as_str().unwrap_or("").to_string();
        if content.is_empty() {
            // Files over 1 MB come without inline content.
            let blob = self
                .call(Method::GET, &["git", "blobs", &sha(&data)?], &[], None)
                .await?;
            content = blob["content"].as_str().unwrap_or("").to_string();
        }
        // GitHub wraps the base64 text in lines.
        content.retain(|c| !c.is_whitespace());
        Ok(Some(STANDARD.decode(content)?))
    }

    /// The open pull requests whose head branch starts with `contrib/`: the
    /// contributions that wait for a review (`GitHubPRSink.open_count`).
    pub async fn count_open(&self) -> Result<usize, Error> {
        let (mut count, mut page) = (0, 1);
        loop {
            let query = [
                ("state", "open"),
                ("per_page", &PAGE_SIZE.to_string()),
                ("page", &page.to_string()),
            ];
            let pulls = self.call(Method::GET, &["pulls"], &query, None).await?;
            let pulls = pulls
                .as_array()
                .ok_or("the pull request list is not a list")?;
            count += pulls
                .iter()
                .filter(|p| {
                    p["head"]["ref"]
                        .as_str()
                        .is_some_and(|r| r.starts_with(BRANCH_PREFIX))
                })
                .count();
            if pulls.len() < PAGE_SIZE {
                return Ok(count);
            }
            page += 1;
        }
    }

    async fn tree(&self, base: &str, entries: Vec<Value>) -> Result<String, Error> {
        let body = json!({"base_tree": base, "tree": entries});
        sha(&self
            .call(Method::POST, &["git", "trees"], &[], Some(body))
            .await?)
    }

    /// Make one commit on top of the commit `parent` and return its sha. Move
    /// no ref. Return `parent` when there is nothing to write.
    ///
    /// Each tree request is sent when its batch is full, so at most one batch
    /// of text is in memory. `enacit4r_contrib` builds all the batches first.
    pub async fn commit_tree(
        &self,
        parent: &str,
        files: Vec<(String, Source)>,
        deletions: &[String],
        message: &str,
    ) -> Result<String, Error> {
        let mut base = parent.to_string();
        let mut entries: Vec<Value> = Vec::new();
        let mut size = 0;
        for (path, source) in files {
            let data = match source {
                Source::Bytes(b) => b,
                Source::File(p) => tokio::fs::read(p).await?,
            };
            // A text file travels inside the tree request. Only a binary file
            // needs a request of its own, one at a time.
            let (entry, cost) = match String::from_utf8(data) {
                Ok(text) => {
                    let cost = text.len();
                    let entry =
                        json!({"path": path, "mode": "100644", "type": "blob", "content": text});
                    (entry, cost)
                }
                Err(binary) => {
                    let content = STANDARD.encode(binary.as_bytes());
                    drop(binary);
                    let body = json!({"content": content, "encoding": "base64"});
                    let blob = self
                        .call(Method::POST, &["git", "blobs"], &[], Some(body))
                        .await?;
                    let entry =
                        json!({"path": path, "mode": "100644", "type": "blob", "sha": sha(&blob)?});
                    (entry, 0)
                }
            };
            // Requests stay under MAX_TREE_BYTES: each next tree builds on
            // the one before.
            if !entries.is_empty() && size + cost > MAX_TREE_BYTES {
                base = self.tree(&base, std::mem::take(&mut entries)).await?;
                size = 0;
            }
            entries.push(entry);
            size += cost;
        }
        entries.extend(
            deletions
                .iter()
                .map(|p| json!({"path": p, "mode": "100644", "type": "blob", "sha": null})),
        );
        if entries.is_empty() {
            return Ok(parent.to_string());
        }
        let tree = self.tree(&base, entries).await?;
        // No author: the App or the token owner is the author. A contributor
        // is not a verified GitHub user, the trailers name them.
        let body = json!({"message": message, "tree": tree, "parents": [parent]});
        sha(&self
            .call(Method::POST, &["git", "commits"], &[], Some(body))
            .await?)
    }

    /// Delete the branch (cleanup after a failed submission). An error is
    /// logged: it must not hide the error that caused the cleanup.
    pub async fn delete_branch(&self, branch: &str) {
        let path = ["git", "refs", "heads", branch];
        if let Err(e) = self.call(Method::DELETE, &path, &[], None).await {
            eprintln!("github: could not delete branch {branch}: {e}");
        }
    }

    /// Submit a contribution as the branch `contrib/<id>` from the head of
    /// `base`, one commit and one pull request (`GitHubPRSink.submit`).
    pub async fn submit(&self, s: Submission<'_>) -> Result<PullRef, Error> {
        let c = s.contributor;
        let branch = format!("{BRANCH_PREFIX}{}", s.id);
        let folder = format!("{FOLDER}/{}/", s.id);
        let paths: Vec<String> = s
            .files
            .iter()
            .map(|(p, _)| p.strip_prefix(&folder).unwrap_or(p).to_string())
            .collect();
        let message = commit_message(&format!("{TITLE} from {}", c.name), c);
        let pull = json!({
            "head": branch,
            "base": s.base,
            "title": format!("{TITLE}: {} ({})", c.name, c.institution),
            "body": pr_body(c, &paths, s.issues),
        });
        let opened = async {
            let head = self
                .call(Method::GET, &["git", "ref", "heads", s.base], &[], None)
                .await?;
            let head = sha(&head["object"])?;
            let commit = self
                .commit_tree(&head, s.files, s.deletions, &message)
                .await?;
            let new_ref = json!({"ref": format!("refs/heads/{branch}"), "sha": commit});
            self.call(Method::POST, &["git", "refs"], &[], Some(new_ref))
                .await?;
            let data = self.call(Method::POST, &["pulls"], &[], Some(pull)).await?;
            match (data["number"].as_u64(), data["html_url"].as_str()) {
                (Some(number), Some(url)) => Ok(PullRef {
                    number,
                    url: url.to_string(),
                }),
                _ => Err(Error::from("the GitHub answer is not a pull request")),
            }
        };
        let pull = match opened.await {
            Ok(pull) => pull,
            Err(e) => {
                self.delete_branch(&branch).await;
                return Err(e);
            }
        };
        if !s.reviewers.is_empty() {
            let path = ["pulls", &pull.number.to_string(), "requested_reviewers"];
            let body = json!({"reviewers": s.reviewers});
            if let Err(e) = self.call(Method::POST, &path, &[], Some(body)).await {
                eprintln!(
                    "github: could not request reviewers on #{}: {e}",
                    pull.number
                );
            }
        }
        Ok(pull)
    }
}

fn api_error(status: StatusCode, data: &Value) -> ApiError {
    ApiError {
        status: status.as_u16(),
        message: data["message"].as_str().unwrap_or("").to_string(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
    use aws_lc_rs::rsa::KeySize;
    use aws_lc_rs::signature::{KeyPair, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
    use axum::extract::{DefaultBodyLimit, State};
    use axum::http::Uri;
    use axum::response::{IntoResponse, Response};
    use axum::{Json, Router};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    pub(crate) struct Seen {
        pub(crate) method: String,
        /// The path with its query, as it came.
        pub(crate) path: String,
        headers: HeaderMap,
        pub(crate) body: Value,
    }

    /// A fake GitHub. It records each request.
    #[derive(Default)]
    pub(crate) struct Stub {
        pub(crate) seen: Vec<Seen>,
        /// (end of the path, status, headers, body): each one answers the
        /// next request to that path, once, in place of the normal answer.
        pub(crate) faults: Vec<Fault>,
        /// The head branches of the open pull requests.
        pub(crate) open: Vec<String>,
        pub(crate) contents: HashMap<String, Value>,
        blobs: HashMap<String, String>,
        expires_at: String,
        new_blobs: usize,
        new_trees: usize,
    }

    pub(crate) type Fault = (&'static str, u16, Vec<(&'static str, &'static str)>, Value);
    pub(crate) type Shared = Arc<Mutex<Stub>>;

    async fn answer(
        State(stub): State<Shared>,
        method: Method,
        uri: Uri,
        headers: HeaderMap,
        body: Bytes,
    ) -> Response {
        let mut s = stub.lock().unwrap();
        s.seen.push(Seen {
            method: method.to_string(),
            path: uri.to_string(),
            headers,
            body: serde_json::from_slice(&body).unwrap_or_default(),
        });
        if let Some(i) = s.faults.iter().position(|f| uri.path().ends_with(f.0)) {
            let (_, status, headers, body) = s.faults.remove(i);
            let headers: HeaderMap = headers
                .into_iter()
                .map(|(k, v)| (k.parse().unwrap(), v.parse().unwrap()))
                .collect();
            return (StatusCode::from_u16(status).unwrap(), headers, Json(body)).into_response();
        }
        let query: HashMap<String, String> = uri
            .query()
            .map(|q| {
                reqwest::Url::parse(&format!("http://x/?{q}"))
                    .unwrap()
                    .query_pairs()
                    .into_owned()
                    .collect()
            })
            .unwrap_or_default();
        // The API can be under a path, as GitHub Enterprise has.
        let path = uri.path().strip_prefix("/api/v3").unwrap_or(uri.path());
        let path = path.strip_prefix("/repos/owner/name").unwrap_or(path);
        let not_found = (StatusCode::NOT_FOUND, Json(json!({"message": "Not Found"})));
        let data = match (method.as_str(), path) {
            ("GET", "/git/ref/heads/main") => json!({"object": {"sha": "base-sha"}}),
            ("POST", "/git/blobs") => {
                s.new_blobs += 1;
                json!({"sha": format!("blob{}", s.new_blobs)})
            }
            ("POST", "/git/trees") => {
                s.new_trees += 1;
                json!({"sha": format!("tree{}", s.new_trees)})
            }
            ("POST", "/git/commits") => json!({"sha": "new-commit"}),
            ("POST", "/git/refs") => json!({}),
            ("POST", "/pulls") => {
                json!({"number": 7, "html_url": "https://github.com/o/r/pull/7"})
            }
            ("POST", "/pulls/7/requested_reviewers") => json!({}),
            ("GET", "/pulls") => {
                let per_page: usize = query["per_page"].parse().unwrap();
                let start = (query["page"].parse::<usize>().unwrap() - 1) * per_page;
                let page = s.open.iter().skip(start).take(per_page);
                page.map(|b| json!({"head": {"ref": b}})).collect()
            }
            ("POST", "/app/installations/2/access_tokens") => {
                json!({"token": "installation-token", "expires_at": s.expires_at})
            }
            ("DELETE", _) => {
                return (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({}))).into_response();
            }
            ("GET", p) => {
                let found = match p.strip_prefix("/contents/") {
                    Some(file) => s.contents.get(file).cloned(),
                    None => p.strip_prefix("/git/blobs/").and_then(|sha| {
                        Some(json!({"content": s.blobs.get(sha)?, "encoding": "base64"}))
                    }),
                };
                match found {
                    Some(v) => v,
                    None => return not_found.into_response(),
                }
            }
            _ => return not_found.into_response(),
        };
        Json(data).into_response()
    }

    pub(crate) fn serve(listener: tokio::net::TcpListener) -> Shared {
        let stub = Shared::default();
        let app = Router::new()
            .fallback(answer)
            .layer(DefaultBodyLimit::disable())
            .with_state(stub.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        stub
    }

    /// A client with the token "t" on a new stub. One second of wait lasts
    /// 5 ms.
    async fn fake() -> (GitHub, Shared) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let mut gh = GitHub::new("owner/name", Some("t"), None, &url).unwrap();
        gh.second = Duration::from_millis(5);
        (gh, serve(listener))
    }

    fn ada() -> Contributor {
        Contributor {
            name: "Ada".into(),
            email: "ada@x.org".into(),
            institution: "EPFL".into(),
            orcid: None,
            note: None,
        }
    }

    fn text(path: &str, content: &str) -> (String, Source) {
        (path.to_string(), Source::Bytes(content.into()))
    }

    fn submission<'a>(c: &'a Contributor, files: Vec<(String, Source)>) -> Submission<'a> {
        Submission {
            base: "main",
            id: "2026-12-10-ada-0a1b2c",
            files,
            deletions: &[],
            contributor: c,
            reviewers: &[],
            issues: &[],
        }
    }

    /// "METHOD path" of each request, in order.
    fn calls(stub: &Shared) -> Vec<String> {
        let s = stub.lock().unwrap();
        s.seen
            .iter()
            .map(|r| format!("{} {}", r.method, r.path))
            .collect()
    }

    /// The bodies of the requests to `path`.
    fn bodies(stub: &Shared, method: &str, path: &str) -> Vec<Value> {
        let s = stub.lock().unwrap();
        let wanted = format!("/repos/owner/name{path}");
        s.seen
            .iter()
            .filter(|r| r.method == method && r.path == wanted)
            .map(|r| r.body.clone())
            .collect()
    }

    // The expected texts below are the output of enacit4r-contrib 0.8.1
    // (`build_commit_message`, `build_pr_body`) for the same input.
    const ADA_MESSAGE: &str =
        "Data contribution from Ada\n\nSubmitted-by: Ada <ada@x.org>\nInstitution: EPFL";

    #[tokio::test]
    async fn submit_293_text_files_in_one_tree_request() {
        let (gh, stub) = fake().await;
        let dir = tempfile::tempdir().unwrap();
        let id = "2026-12-10-ada-0a1b2c";
        let mut files = Vec::new();
        for i in 0..293 {
            let path = format!("submissions/{id}/02_fd_curve/f{i}.csv");
            let content = format!("\u{feff}id;δ\n{i};1\n");
            // Half of the files come from disk, as the upload leaves them.
            if i % 2 == 0 {
                let local = dir.path().join(format!("f{i}"));
                std::fs::write(&local, &content).unwrap();
                files.push((path, Source::File(local)));
            } else {
                files.push((path, Source::Bytes(content.into_bytes())));
            }
        }
        let c = ada();
        let reviewers = ["alice".to_string(), "bob".to_string()];
        let mut s = submission(&c, files);
        s.reviewers = &reviewers;
        let pull = gh.submit(s).await.unwrap();
        assert_eq!(
            pull,
            PullRef {
                number: 7,
                url: "https://github.com/o/r/pull/7".into()
            }
        );
        // No blob request, one tree request.
        let repo = "/repos/owner/name";
        assert_eq!(
            calls(&stub),
            [
                format!("GET {repo}/git/ref/heads/main"),
                format!("POST {repo}/git/trees"),
                format!("POST {repo}/git/commits"),
                format!("POST {repo}/git/refs"),
                format!("POST {repo}/pulls"),
                format!("POST {repo}/pulls/7/requested_reviewers"),
            ]
        );
        let tree = &bodies(&stub, "POST", "/git/trees")[0];
        // GitHub takes a commit sha as base_tree and uses that commit's tree.
        assert_eq!(tree["base_tree"], "base-sha");
        let entries = tree["tree"].as_array().unwrap();
        assert_eq!(entries.len(), 293);
        for (i, e) in entries.iter().enumerate() {
            let path = format!("submissions/{id}/02_fd_curve/f{i}.csv");
            let content = format!("\u{feff}id;δ\n{i};1\n");
            let entry = json!({"path": path, "mode": "100644", "type": "blob", "content": content});
            assert_eq!(*e, entry);
        }
        // The App or the token owner is the author: no author field.
        assert_eq!(
            bodies(&stub, "POST", "/git/commits"),
            [json!({"message": ADA_MESSAGE, "tree": "tree1", "parents": ["base-sha"]})]
        );
        assert_eq!(
            bodies(&stub, "POST", "/git/refs"),
            [json!({"ref": format!("refs/heads/contrib/{id}"), "sha": "new-commit"})]
        );
        let pull = &bodies(&stub, "POST", "/pulls")[0];
        let body = pull["body"].as_str().unwrap();
        assert_eq!(
            json!({"head": pull["head"], "base": pull["base"], "title": pull["title"]}),
            json!({"head": format!("contrib/{id}"), "base": "main",
                   "title": "Data contribution: Ada (EPFL)"})
        );
        assert_eq!(pull.as_object().unwrap().len(), 4);
        let start = "## Contributor\n\n- Name: Ada\n- Email: ada@x.org\n- Institution: EPFL\n\n\
                     <details><summary>Files (293)</summary>\n\n- `02_fd_curve/f0.csv`\n- `02_fd_curve/f1.csv`\n";
        assert!(body.starts_with(start), "{body}");
        let end = "- `02_fd_curve/f292.csv`\n\n</details>\n\nChecked by enacit4r-contrib";
        assert!(body.ends_with(end), "{body}");
        assert_eq!(body.lines().count(), 8 + 293 + 4);
        assert_eq!(
            bodies(&stub, "POST", "/pulls/7/requested_reviewers"),
            [json!({"reviewers": ["alice", "bob"]})]
        );
        let s = stub.lock().unwrap();
        for r in &s.seen {
            assert_eq!(r.headers["authorization"], "token t");
            assert_eq!(r.headers["accept"], "application/vnd.github+json");
            assert_eq!(r.headers["x-github-api-version"], "2022-11-28");
            assert_eq!(r.headers["user-agent"], "eesd-import");
        }
        assert_eq!(s.seen[1].headers["content-type"], "application/json");
    }

    #[tokio::test]
    async fn a_binary_file_is_one_base64_blob_request() {
        let (gh, stub) = fake().await;
        let png = b"\x89PNG\x00\xff".to_vec();
        let files = vec![
            ("img.png".to_string(), Source::Bytes(png.clone())),
            text("a.csv", "id\n1\n"),
        ];
        let commit = gh.commit_tree("p", files, &[], "msg").await.unwrap();
        assert_eq!(commit, "new-commit");
        // Binary goes as a base64 blob, text inside the tree: GitHub stores
        // the same bytes.
        assert_eq!(
            bodies(&stub, "POST", "/git/blobs"),
            [json!({"content": STANDARD.encode(&png), "encoding": "base64"})]
        );
        assert_eq!(
            bodies(&stub, "POST", "/git/trees"),
            [json!({"base_tree": "p", "tree": [
                {"path": "img.png", "mode": "100644", "type": "blob", "sha": "blob1"},
                {"path": "a.csv", "mode": "100644", "type": "blob", "content": "id\n1\n"},
            ]})]
        );
        assert_eq!(
            bodies(&stub, "POST", "/git/commits"),
            [json!({"message": "msg", "tree": "tree1", "parents": ["p"]})]
        );
        // No ref moves.
        assert_eq!(calls(&stub).len(), 3);
    }

    #[tokio::test]
    async fn text_over_the_cap_goes_in_chained_trees() {
        let (gh, stub) = fake().await;
        // Five files of 1 MiB: two fit in a request of 2 MiB.
        let mib = "x".repeat(1 << 20);
        let mut files: Vec<_> = (0..5).map(|i| text(&format!("f{i}.csv"), &mib)).collect();
        // A binary file costs nothing: it joins the last tree.
        files.push(("z.bin".to_string(), Source::Bytes(vec![0xff, 0])));
        let gone = ["gone.txt".to_string()];
        gh.commit_tree("p", files, &gone, "m").await.unwrap();
        let trees = bodies(&stub, "POST", "/git/trees");
        let paths: Vec<Vec<&str>> = trees
            .iter()
            .map(|t| {
                let entries = t["tree"].as_array().unwrap().iter();
                entries.map(|e| e["path"].as_str().unwrap()).collect()
            })
            .collect();
        assert_eq!(
            paths,
            [
                vec!["f0.csv", "f1.csv"],
                vec!["f2.csv", "f3.csv"],
                vec!["f4.csv", "z.bin", "gone.txt"]
            ]
        );
        // Each tree builds on the one before.
        let bases: Vec<&Value> = trees.iter().map(|t| &t["base_tree"]).collect();
        assert_eq!(bases, ["p", "tree1", "tree2"]);
        let text_bytes = |t: &Value| -> usize {
            let entries = t["tree"].as_array().unwrap().iter();
            entries
                .map(|e| e["content"].as_str().map_or(0, str::len))
                .sum()
        };
        assert!(trees.iter().all(|t| text_bytes(t) <= MAX_TREE_BYTES));
        assert_eq!(bodies(&stub, "POST", "/git/blobs").len(), 1);
        let commit = &bodies(&stub, "POST", "/git/commits")[0];
        assert_eq!(commit["tree"], "tree3");
        assert_eq!(commit["parents"], json!(["p"]));
    }

    #[tokio::test]
    async fn deletions_are_entries_with_a_null_sha() {
        let (gh, stub) = fake().await;
        let gone = ["gone.txt".to_string(), "old/b.csv".to_string()];
        let files = vec![text("new.txt", "two\n")];
        gh.commit_tree("p", files, &gone, "m").await.unwrap();
        assert_eq!(
            bodies(&stub, "POST", "/git/trees"),
            [json!({"base_tree": "p", "tree": [
                {"path": "new.txt", "mode": "100644", "type": "blob", "content": "two\n"},
                {"path": "gone.txt", "mode": "100644", "type": "blob", "sha": null},
                {"path": "old/b.csv", "mode": "100644", "type": "blob", "sha": null},
            ]})]
        );
        // The null is in the request, not left out.
        let entry = &bodies(&stub, "POST", "/git/trees")[0]["tree"][1];
        assert!(entry.as_object().unwrap().contains_key("sha"));
    }

    #[tokio::test]
    async fn nothing_to_write_returns_the_parent() {
        let (gh, stub) = fake().await;
        assert_eq!(gh.commit_tree("p", vec![], &[], "m").await.unwrap(), "p");
        assert!(calls(&stub).is_empty());
    }

    #[tokio::test]
    async fn a_502_then_200_succeeds() {
        let (gh, stub) = fake().await;
        let html = json!("<html>Bad Gateway</html>");
        stub.lock().unwrap().faults = vec![
            ("/git/trees", 502, vec![], html.clone()),
            ("/pulls", 503, vec![], html.clone()),
            ("/pulls", 500, vec![], html),
        ];
        let c = ada();
        let pull = gh.submit(submission(&c, vec![text("a.csv", "1\n")])).await;
        assert_eq!(pull.unwrap().number, 7);
        let all = calls(&stub);
        let count = |end: &str| all.iter().filter(|c| c.ends_with(end)).count();
        assert_eq!(
            (count("POST /repos/owner/name/git/trees"), count("/pulls")),
            (2, 3)
        );
        // The retry sends the same body.
        let trees = bodies(&stub, "POST", "/git/trees");
        assert_eq!(trees[0], trees[1]);
        assert_eq!(trees[0]["tree"][0]["content"], "1\n");
        assert!(!all.iter().any(|c| c.starts_with("DELETE")));
    }

    #[tokio::test]
    async fn a_server_error_stops_after_three_retries_and_the_branch_is_removed() {
        let (gh, stub) = fake().await;
        stub.lock().unwrap().faults = (0..9).map(|_| ("/pulls", 500, vec![], json!({}))).collect();
        let c = ada();
        let start = Instant::now();
        let error = gh
            .submit(submission(&c, vec![text("a.csv", "1\n")]))
            .await
            .unwrap_err();
        // Waits of 1, 4 and 9 seconds, here of 5 ms each.
        assert!(start.elapsed() >= Duration::from_millis(70));
        assert_eq!(error.downcast_ref::<ApiError>().unwrap().status, 500);
        let all = calls(&stub);
        assert_eq!(all.iter().filter(|c| c.ends_with("/pulls")).count(), 4);
        // The cleanup fails too (422): the first error is the one returned.
        assert_eq!(
            all.last().unwrap(),
            "DELETE /repos/owner/name/git/refs/heads/contrib/2026-12-10-ada-0a1b2c"
        );
    }

    #[tokio::test]
    async fn a_secondary_rate_limit_is_retried_after_the_wait() {
        let (gh, stub) = fake().await;
        let message = json!({"message": "You have exceeded a secondary rate limit."});
        stub.lock().unwrap().faults = vec![
            (
                "/git/trees",
                403,
                vec![("retry-after", "20")],
                message.clone(),
            ),
            ("/git/commits", 429, vec![("retry-after", "0")], json!({})),
            // Without the header, the message is enough: one minute.
            ("/git/refs", 403, vec![], message),
        ];
        let c = ada();
        let start = Instant::now();
        let pull = gh.submit(submission(&c, vec![text("a.csv", "1\n")])).await;
        assert_eq!(pull.unwrap().number, 7);
        // 20 and 60 seconds of 5 ms.
        assert!(start.elapsed() >= Duration::from_millis(400));
        let all = calls(&stub);
        let count = |end: &str| all.iter().filter(|c| c.ends_with(end)).count();
        assert_eq!(
            (
                count("/git/trees"),
                count("/git/commits"),
                count("/git/refs")
            ),
            (2, 2, 2)
        );
    }

    #[tokio::test]
    async fn rate_limits_that_are_not_retried() {
        let (gh, stub) = fake().await;
        let limited = vec![("retry-after", "1")];
        stub.lock().unwrap().faults = vec![
            // A plain 403 is not a rate limit.
            (
                "/pulls",
                403,
                vec![],
                json!({"message": "Resource not accessible"}),
            ),
            // A second rate limit on the same request is an error.
            ("/pulls", 403, limited.clone(), json!({})),
            ("/pulls", 403, limited, json!({"message": "again"})),
            // A wait of more than a minute is an error.
            ("/pulls", 429, vec![("retry-after", "3600")], json!({})),
        ];
        for (requests, message) in [(1, "Resource not accessible"), (3, "again"), (4, "")] {
            let error = gh.count_open().await.unwrap_err();
            let error = error.downcast_ref::<ApiError>().unwrap();
            assert_eq!(error.message, message);
            assert_eq!(calls(&stub).len(), requests);
        }
        // The primary rate limit: wait until the reset time.
        assert_eq!(gh.count_open().await.unwrap(), 0);
        let mut headers = HeaderMap::new();
        headers.insert("x-ratelimit-remaining", "0".parse().unwrap());
        headers.insert(
            "x-ratelimit-reset",
            (now() + 30).to_string().parse().unwrap(),
        );
        let wait = rate_limit_wait(StatusCode::FORBIDDEN, &headers, &Value::Null).unwrap();
        assert!((28..=30).contains(&wait), "{wait}");
        headers.remove("x-ratelimit-reset");
        assert_eq!(
            rate_limit_wait(StatusCode::FORBIDDEN, &headers, &Value::Null),
            Some(60)
        );
        assert_eq!(
            rate_limit_wait(StatusCode::NOT_FOUND, &headers, &Value::Null),
            None
        );
    }

    #[tokio::test]
    async fn a_connection_error_is_retried() {
        // Nothing listens on the port for the first attempt. The socket is
        // bound, so no other test takes the port.
        let socket = tokio::net::TcpSocket::new_v4().unwrap();
        socket.bind("127.0.0.1:0".parse().unwrap()).unwrap();
        let address = socket.local_addr().unwrap();
        let url = format!("http://{address}");
        let mut gh = GitHub::new("owner/name", Some("t"), None, &url).unwrap();
        gh.second = Duration::from_millis(200);
        let late = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            serve(socket.listen(16).unwrap())
        });
        assert_eq!(gh.count_open().await.unwrap(), 0);
        assert_eq!(calls(&late.await.unwrap()).len(), 1);

        // No server at all: an error after the retries.
        let mut gh = GitHub::new("owner/name", Some("t"), None, "http://127.0.0.1:1").unwrap();
        gh.second = Duration::from_millis(1);
        assert!(gh.count_open().await.is_err());
    }

    #[tokio::test]
    async fn a_failed_pull_request_removes_the_branch_and_reviewers_can_fail() {
        let (gh, stub) = fake().await;
        let refused = json!({"message": "Validation Failed"});
        stub.lock().unwrap().faults = vec![("/pulls", 422, vec![], refused.clone())];
        let c = ada();
        let error = gh
            .submit(submission(&c, vec![text("a.csv", "1\n")]))
            .await
            .unwrap_err();
        assert_eq!(error.to_string(), "GitHub answered 422: Validation Failed");
        assert!(calls(&stub).last().unwrap().starts_with("DELETE "));

        stub.lock().unwrap().faults = vec![("/requested_reviewers", 422, vec![], refused)];
        let reviewers = ["nobody".to_string()];
        let mut s = submission(&c, vec![text("a.csv", "1\n")]);
        s.reviewers = &reviewers;
        assert_eq!(gh.submit(s).await.unwrap().number, 7);
    }

    #[tokio::test]
    async fn get_file() {
        let (gh, stub) = fake().await;
        let encoded = STANDARD.encode("x".repeat(100));
        let wrapped = format!("{}\n{}\n", &encoded[..60], &encoded[60..]);
        {
            let mut s = stub.lock().unwrap();
            let file =
                |content: &str, sha: &str| json!({"type": "file", "content": content, "sha": sha});
            s.contents
                .insert(".gitattributes".into(), file(&wrapped, "s"));
            s.contents
                .insert("a%20b/c%23d.txt".into(), file(&wrapped, "s"));
            s.contents.insert("big.bin".into(), file("", "big"));
            s.contents
                .insert("data".into(), json!([{"type": "file", "name": "a.csv"}]));
            s.blobs
                .insert("big".into(), STANDARD.encode(b"\x00\xffbig"));
        }
        let x100 = Some(vec![b'x'; 100]);
        assert_eq!(gh.get_file(None, ".gitattributes").await.unwrap(), x100);
        assert_eq!(
            gh.get_file(Some("contrib/dev"), ".gitattributes")
                .await
                .unwrap(),
            x100
        );
        // Each part of the path is escaped.
        assert_eq!(gh.get_file(None, "a b/c#d.txt").await.unwrap(), x100);
        assert_eq!(
            calls(&stub),
            [
                "GET /repos/owner/name/contents/.gitattributes",
                "GET /repos/owner/name/contents/.gitattributes?ref=contrib%2Fdev",
                "GET /repos/owner/name/contents/a%20b/c%23d.txt",
            ]
        );
        // Files over 1 MB come from the blob API.
        let big = gh.get_file(None, "big.bin").await.unwrap();
        assert_eq!(big, Some(b"\x00\xffbig".to_vec()));
        assert_eq!(
            calls(&stub).last().unwrap(),
            "GET /repos/owner/name/git/blobs/big"
        );
        assert_eq!(gh.get_file(None, "nope.csv").await.unwrap(), None);
        assert!(gh.get_file(None, "data").await.is_err());
        stub.lock().unwrap().faults = vec![("/contents/x", 401, vec![], json!({}))];
        assert!(gh.get_file(None, "x").await.is_err());
    }

    #[tokio::test]
    async fn count_open_reads_all_pages() {
        let (gh, stub) = fake().await;
        let mut open: Vec<String> = (0..101).map(|i| format!("contrib/b{i}")).collect();
        open.insert(3, "fix/typo".into());
        open.insert(50, "contributors".into());
        stub.lock().unwrap().open = open;
        assert_eq!(gh.count_open().await.unwrap(), 101);
        assert_eq!(
            calls(&stub),
            [
                "GET /repos/owner/name/pulls?state=open&per_page=100&page=1",
                "GET /repos/owner/name/pulls?state=open&per_page=100&page=2",
            ]
        );
    }

    #[tokio::test]
    async fn app_auth_signs_a_token_and_keeps_the_installation_token() {
        // A new key for each run, in the two formats: PKCS#8, and PKCS#1 (what
        // GitHub gives), which is the PKCS#8 text without its 26-byte header.
        let key = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
        let pkcs8 = AsDer::<Pkcs8V1Der>::as_der(&key).unwrap();
        let pems = [
            format!(
                "-----BEGIN PRIVATE KEY-----\\n{}\\n-----END PRIVATE KEY-----\\n",
                STANDARD.encode(pkcs8.as_ref())
            ),
            format!(
                "-----BEGIN RSA PRIVATE KEY-----\n{}\n-----END RSA PRIVATE KEY-----\n",
                STANDARD.encode(&pkcs8.as_ref()[26..])
            ),
        ];
        // (expires_at, token requests for two calls)
        let cases = [("2099-01-01T00:00:00Z", 1), ("2020-01-01T00:00:00Z", 2)];
        for (pem, (expires_at, token_requests)) in pems.into_iter().zip(cases) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            // An API under a path, as GitHub Enterprise has.
            let url = format!("http://{}/api/v3/", listener.local_addr().unwrap());
            let stub = serve(listener);
            stub.lock().unwrap().expires_at = expires_at.into();
            let app = AppAuth {
                app_id: "123".into(),
                private_key: pem,
                installation_id: 2,
            };
            // The App wins over the token.
            let gh = GitHub::new("owner/name", Some("t"), Some(app), &url).unwrap();
            assert_eq!(gh.count_open().await.unwrap(), 0);
            assert_eq!(gh.count_open().await.unwrap(), 0);
            let s = stub.lock().unwrap();
            let token_path = "/api/v3/app/installations/2/access_tokens";
            let tokens: Vec<&Seen> = s.seen.iter().filter(|r| r.path == token_path).collect();
            assert_eq!(tokens.len(), token_requests);
            assert_eq!(s.seen.len(), 2 + token_requests);
            assert_eq!(
                s.seen[1].headers["authorization"],
                "token installation-token"
            );
            assert!(
                s.seen[1]
                    .path
                    .starts_with("/api/v3/repos/owner/name/pulls?")
            );

            let bearer = tokens[0].headers["authorization"].to_str().unwrap();
            let parts: Vec<&str> = bearer.strip_prefix("Bearer ").unwrap().split('.').collect();
            let json = |part: &str| -> Value {
                serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap()
            };
            assert_eq!(json(parts[0]), json!({"alg": "RS256", "typ": "JWT"}));
            let claims = json(parts[1]);
            assert_eq!(claims["iss"], "123");
            let (iat, exp) = (
                claims["iat"].as_u64().unwrap(),
                claims["exp"].as_u64().unwrap(),
            );
            assert_eq!(exp - iat, 600);
            assert!((now() - 62..=now() - 60).contains(&iat));
            UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, key.public_key().as_ref())
                .verify(
                    format!("{}.{}", parts[0], parts[1]).as_bytes(),
                    &URL_SAFE_NO_PAD.decode(parts[2]).unwrap(),
                )
                .unwrap();
        }
    }

    /// An axum handler needs futures that can move between threads.
    #[test]
    fn the_futures_are_send() {
        fn send<T: Send>(_: T) {}
        fn sync<T: Sync>(_: &T) {}
        let gh = GitHub::new("o/r", Some("t"), None, DEFAULT_API_URL).unwrap();
        sync(&gh);
        let c = ada();
        send(gh.submit(submission(&c, vec![])));
        send(gh.get_file(None, "a"));
        send(gh.count_open());
        send(gh.commit_tree("p", vec![], &[], "m"));
        send(gh.delete_branch("b"));
    }

    #[test]
    fn constructor_rejects() {
        let new = |repo, token| GitHub::new(repo, token, None, DEFAULT_API_URL);
        assert!(new("o/r", Some("t")).is_ok());
        for (repo, token) in [
            ("o/r", None),
            ("o/r", Some("")),
            ("noslash", Some("t")),
            ("a/b/c", Some("t")),
            ("/r", Some("t")),
            ("o/", Some("t")),
        ] {
            assert!(new(repo, token).is_err(), "{repo} {token:?}");
        }
        let app = AppAuth {
            app_id: "1".into(),
            private_key: "-----BEGIN\\nKEY".into(),
            installation_id: 2,
        };
        assert!(GitHub::new("o/r", None, Some(app), DEFAULT_API_URL).is_err());
        assert!(GitHub::new("o/r", Some("t"), None, "not a url").is_err());
    }

    #[test]
    fn expiry_time() {
        assert_eq!(epoch("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(epoch("2016-07-11T22:14:10Z"), Some(1_468_275_250));
        assert_eq!(epoch("2024-02-29T23:59:59Z"), Some(1_709_251_199));
        assert_eq!(epoch("2026-12-10T00:00:00Z"), Some(1_796_860_800));
        assert_eq!(epoch("2026-12-10 00:00:00Z"), None);
        assert_eq!(epoch("soon"), None);
    }

    #[test]
    fn message_and_body_are_those_of_python() {
        let ada = ada();
        assert_eq!(
            commit_message("Data contribution from Ada", &ada),
            ADA_MESSAGE
        );
        assert_eq!(
            pr_body(&ada, &["a.csv".to_string()], &[]),
            "## Contributor\n\n- Name: Ada\n- Email: ada@x.org\n- Institution: EPFL\n\n\
             <details><summary>Files (1)</summary>\n\n- `a.csv`\n\n</details>\n\n\
             Checked by enacit4r-contrib"
        );

        let zoe = Contributor {
            name: "Zoë  O'Brien <x>".into(),
            email: "zoe@lab.example".into(),
            institution: "Lab @home".into(),
            orcid: Some("0000-0002-1825-009X".into()),
            note: Some("Ask @bob or bob@lab.example.\r\nSecond line\n\nfourth".into()),
        };
        assert_eq!(
            commit_message(&format!("Data contribution from {}", zoe.name), &zoe),
            "Data contribution from Zoë O'Brien <x>\n\n\
             Submitted-by: Zoë O'Brien x <zoe@lab.example>\nInstitution: Lab @home\n\
             ORCID: 0000-0002-1825-009X"
        );
        let warning = |message: &str, file: Option<&str>, row, column: Option<&str>| Issue {
            message: message.into(),
            file: file.map(Into::into),
            row,
            column: column.map(Into::into),
            value: None,
            severity: "warning",
        };
        let issues = [
            warning(
                "Photos dropped by @upload",
                Some("07_fig_setup/a.jpg"),
                None,
                None,
            ),
            Issue::error("not listed", Some("a.csv")),
            warning("odd value", Some("a.csv"), Some(3), Some("H")),
            warning("plain", None, None, None),
        ];
        let paths = ["a.csv".to_string(), "02_fd_curve/b.csv".to_string()];
        assert_eq!(
            pr_body(&zoe, &paths, &issues),
            "## Contributor\n\n- Name: Zoë  O'Brien <x>\n- Email: zoe@lab.example\n\
             - Institution: Lab @\u{200b}home\n- ORCID: 0000-0002-1825-009X\n\n\
             > Ask @\u{200b}bob or bob@lab.example.\n> Second line\n> \n> fourth\n\n\
             <details><summary>Files (2)</summary>\n\n- `a.csv`\n- `02_fd_curve/b.csv`\n\n\
             </details>\n\n## Warnings\n\n\
             - Photos dropped by @\u{200b}upload (file 07_fig_setup/a.jpg)\n\
             - odd value (file a.csv, row 3, column H)\n- plain\n\n\
             Checked by enacit4r-contrib"
        );
    }
}
