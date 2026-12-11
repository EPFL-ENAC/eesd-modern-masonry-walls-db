//! Git LFS uploads, as `enacit4r_contrib.lfs.LfsStore`: a file that matches a
//! tracked pattern goes to the LFS server, and the commit holds its pointer.
//!
//! Batch API: <https://github.com/git-lfs/git-lfs/blob/main/docs/api/batch.md>

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use futures_util::{StreamExt, TryStreamExt, stream};
use reqwest::header::{CONTENT_LENGTH, CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::photos::Error;
use crate::upload::fnmatch;

const MEDIA_TYPE: &str = "application/vnd.git-lfs+json";
/// One wait before an upload is tried again. The tests shorten it.
const RETRY_WAIT: std::time::Duration =
    std::time::Duration::from_millis(if cfg!(test) { 5 } else { 1000 });
const MAX_UPLOADS: usize = 4;
const BATCH: usize = 20; // objects per batch request: fresh credentials for each group
const CHUNK: usize = 1 << 20;

/// The patterns of the `filter=lfs` lines of a `.gitattributes` text.
pub fn patterns(gitattributes: &str) -> Vec<String> {
    gitattributes
        .lines()
        .filter_map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            let lfs = words.len() > 1 && !words[0].starts_with('#');
            (lfs && words[1..].contains(&"filter=lfs")).then(|| words[0].to_string())
        })
        .collect()
}

/// True if `path` matches a pattern such as `*.tif` or `submissions/**/*.jpg`.
/// A pattern without a slash matches the file name in any folder.
pub fn tracked(path: &str, patterns: &[String]) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    patterns.iter().any(|p| {
        if !p.trim_matches('/').contains('/') {
            return fnmatch(name, p);
        }
        let p = p.trim_start_matches('/');
        // "a/**/b" also matches "a/b".
        fnmatch(path, p) || fnmatch(path, &p.replace("/**/", "/"))
    })
}

pub fn pointer(oid: &str, size: u64) -> Vec<u8> {
    format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {size}\n")
        .into_bytes()
}

/// SHA256 and size of a file, read in chunks.
pub fn digest(path: &Path) -> std::io::Result<(String, u64)> {
    let mut f = std::fs::File::open(path)?;
    let (mut h, mut buf, mut size) = (Sha256::new(), vec![0u8; CHUNK], 0u64);
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok((hex::encode(h.finalize()), size));
        }
        h.update(&buf[..n]);
        size += n as u64;
    }
}

pub struct LfsStore {
    pub url: String,
    pub token_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub client: reqwest::Client,
}

#[derive(Deserialize)]
struct Action {
    href: String,
    #[serde(default)]
    header: HashMap<String, String>,
}

/// A local file to upload: its path and size.
type Objects = Vec<(String, PathBuf, u64)>;

impl LfsStore {
    /// `files` with each tracked file uploaded and replaced by its pointer;
    /// the other files are read. A tracked file is hashed and sent in chunks.
    pub async fn store(
        &self,
        files: Vec<(String, PathBuf)>,
        patterns: &[String],
    ) -> Result<Vec<(String, Vec<u8>)>, Error> {
        let mut out = Vec::new();
        let mut objects: Objects = Vec::new();
        for (path, local) in files {
            if !tracked(&path, patterns) {
                out.push((path, tokio::fs::read(&local).await?));
                continue;
            }
            let file = local.clone();
            let (oid, size) = tokio::task::spawn_blocking(move || digest(&file)).await??;
            if !objects.iter().any(|(o, _, _)| *o == oid) {
                objects.push((oid.clone(), local, size));
            }
            out.push((path, pointer(&oid, size)));
        }
        for group in objects.chunks(BATCH) {
            self.batch(group).await?;
        }
        Ok(out)
    }

    /// A new access token from the OAuth 2 client credentials grant.
    async fn token(&self) -> Result<String, Error> {
        let r = self
            .client
            .post(&self.token_url)
            .form(&[
                ("grant_type", "client_credentials"),
                ("client_id", &self.client_id),
                ("client_secret", &self.client_secret),
            ])
            .send()
            .await?;
        if r.status() != 200 {
            return Err(format!("token endpoint answered {}", r.status()).into());
        }
        let body: Value = r.json().await?;
        match body["access_token"].as_str() {
            Some(t) if !t.is_empty() => Ok(t.to_string()),
            _ => Err("token endpoint answered no access_token".into()),
        }
    }

    async fn batch(&self, objects: &[(String, PathBuf, u64)]) -> Result<(), Error> {
        let token = self.token().await?;
        let answer = self
            .client
            .post(format!("{}/objects/batch", self.url.trim_end_matches('/')))
            .basic_auth("git", Some(&token))
            .header("Accept", MEDIA_TYPE)
            .header(CONTENT_TYPE, MEDIA_TYPE)
            .body(serde_json::to_vec(&json!({
                "operation": "upload",
                "transfers": ["basic"],
                "objects": objects.iter().map(|(o, _, n)| json!({"oid": o, "size": n})).collect::<Vec<_>>(),
                "hash_algo": "sha256",
            }))?)
            .send()
            .await?;
        if answer.status() != 200 {
            return Err(format!("LFS batch answered {}", answer.status()).into());
        }
        let answer: Value = answer.json().await?;
        let listed = answer["objects"].as_array().cloned().unwrap_or_default();
        stream::iter(listed.into_iter().map(|obj| self.one(obj, objects, &token)))
            .buffer_unordered(MAX_UPLOADS)
            .try_collect::<Vec<()>>()
            .await?;
        Ok(())
    }

    /// Uploads and verifies one object. The upload and the verify are safe to
    /// repeat, so a server error (5xx) or a failed connection is tried again:
    /// 3 more times, after 1, 4 and 9 waits. git-lfs retries in the same way.
    async fn one(
        &self,
        obj: Value,
        objects: &[(String, PathBuf, u64)],
        token: &str,
    ) -> Result<(), Error> {
        let mut attempt = 0u32;
        loop {
            let e = match self.once(&obj, objects, token).await {
                Ok(()) => return Ok(()),
                Err(e) => e,
            };
            attempt += 1;
            let again = e.downcast_ref::<reqwest::Error>().is_some()
                || e.to_string().contains(" answered 5");
            if !again || attempt > 3 {
                return Err(e);
            }
            eprintln!("LFS: {e}, try {attempt} of 3 again");
            tokio::time::sleep(RETRY_WAIT * attempt * attempt).await;
        }
    }

    async fn once(
        &self,
        obj: &Value,
        objects: &[(String, PathBuf, u64)],
        token: &str,
    ) -> Result<(), Error> {
        let oid = obj["oid"].as_str().unwrap_or_default();
        let Some((_, local, size)) = objects.iter().find(|(o, _, _)| o == oid) else {
            return Err(format!("LFS batch answered an unknown object {oid:?}").into());
        };
        if let Some(e) = obj.get("error") {
            return Err(format!("LFS refused {oid}: {} {}", e["code"], e["message"]).into());
        }
        let Some(upload) = obj["actions"].get("upload") else {
            return Ok(()); // The server has it already.
        };
        let upload: Action = serde_json::from_value(upload.clone())?;
        // An explicit Content-Length: a streamed body would go chunked
        // otherwise, and storage servers (S3 presigned URLs) refuse chunked.
        let file = tokio::fs::File::open(local).await?;
        let body =
            reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::with_capacity(file, CHUNK));
        let r = self
            .request(reqwest::Method::PUT, &upload, token)?
            .header(CONTENT_TYPE, "application/octet-stream")
            .header(CONTENT_LENGTH, size.to_string())
            .headers(headers(&upload)?)
            .body(body)
            .send()
            .await?;
        if !matches!(r.status().as_u16(), 200 | 201) {
            return Err(format!("LFS upload answered {}", r.status()).into());
        }
        if let Some(verify) = obj["actions"].get("verify") {
            let verify: Action = serde_json::from_value(verify.clone())?;
            let r = self
                .request(reqwest::Method::POST, &verify, token)?
                .header("Accept", MEDIA_TYPE)
                .header(CONTENT_TYPE, MEDIA_TYPE)
                .headers(headers(&verify)?)
                .body(serde_json::to_vec(&json!({"oid": oid, "size": size}))?)
                .send()
                .await?;
            if r.status() != 200 {
                return Err(format!("LFS verify answered {}", r.status()).into());
            }
        }
        Ok(())
    }

    /// A request to `action`, with our credentials only if it carries none and
    /// points to the LFS host, as git-lfs does. A storage host never gets them.
    fn request(
        &self,
        method: reqwest::Method,
        action: &Action,
        token: &str,
    ) -> Result<reqwest::RequestBuilder, Error> {
        let href = reqwest::Url::parse(&action.href)?;
        let ours = reqwest::Url::parse(&self.url)?;
        let has_auth = action
            .header
            .keys()
            .any(|k| k.eq_ignore_ascii_case("authorization"));
        let builder = self.client.request(method, href.clone());
        Ok(if has_auth || href.host_str() != ours.host_str() {
            builder
        } else {
            builder.basic_auth("git", Some(token))
        })
    }
}

fn headers(action: &Action) -> Result<HeaderMap, Error> {
    let mut map = HeaderMap::new();
    for (k, v) in &action.header {
        map.insert(
            HeaderName::from_bytes(k.as_bytes())?,
            HeaderValue::from_str(v)?,
        );
    }
    Ok(map)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use axum::extract::{Path as UrlPath, Request, State};
    use axum::routing::{post, put};
    use axum::{Json, Router};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub(crate) struct Seen {
        tokens: usize,
        batch_sizes: Vec<usize>,
        /// (oid, Authorization sent, Content-Length, chunked, sha256 ok)
        pub(crate) puts: Vec<(String, bool, Option<String>, bool, bool)>,
        verified: Vec<String>,
        /// The number of next verify calls that answer 503.
        pub(crate) verify_faults: usize,
    }

    pub(crate) type Shared = Arc<Mutex<Seen>>;

    /// A fake LFS server. Odd objects get an upload URL on another host name
    /// ("localhost" instead of "127.0.0.1"): they must get no credentials.
    pub(crate) async fn fake() -> (String, Shared) {
        let seen = Shared::default();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = Router::new()
            .route(
                "/token",
                post(|State(s): State<Shared>| async move {
                    s.lock().unwrap().tokens += 1;
                    Json(json!({"access_token": "t"}))
                }),
            )
            .route(
                "/lfs/objects/batch",
                post(move |State(s): State<Shared>, Json(body): Json<Value>| async move {
                    let objects = body["objects"].as_array().unwrap().clone();
                    s.lock().unwrap().batch_sizes.push(objects.len());
                    let objects: Vec<Value> = objects
                        .iter()
                        .enumerate()
                        .map(|(i, o)| {
                            let host = if i % 2 == 1 { "localhost" } else { "127.0.0.1" };
                            let oid = o["oid"].as_str().unwrap();
                            json!({"oid": oid, "size": o["size"], "actions": {
                                "upload": {"href": format!("http://{host}:{port}/up/{oid}")},
                                "verify": {"href": format!("http://127.0.0.1:{port}/verify")},
                            }})
                        })
                        .collect();
                    Json(json!({"transfer": "basic", "objects": objects}))
                }),
            )
            .route(
                "/up/{oid}",
                put(|State(s): State<Shared>, UrlPath(oid): UrlPath<String>, req: Request| async move {
                    let h = req.headers().clone();
                    let body = axum::body::to_bytes(req.into_body(), usize::MAX).await.unwrap();
                    let ok = hex::encode(Sha256::digest(&body)) == oid;
                    s.lock().unwrap().puts.push((
                        oid,
                        h.contains_key("authorization"),
                        h.get("content-length").map(|v| v.to_str().unwrap().into()),
                        h.contains_key("transfer-encoding"),
                        ok,
                    ));
                }),
            )
            .route(
                "/verify",
                post(|State(s): State<Shared>, Json(body): Json<Value>| async move {
                    let mut s = s.lock().unwrap();
                    if s.verify_faults > 0 {
                        s.verify_faults -= 1;
                        return axum::http::StatusCode::SERVICE_UNAVAILABLE;
                    }
                    s.verified.push(body["oid"].as_str().unwrap().into());
                    axum::http::StatusCode::OK
                }),
            )
            .with_state(seen.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://127.0.0.1:{port}"), seen)
    }

    #[tokio::test]
    async fn uploads_in_batches_with_pointers() {
        let (base, seen) = fake().await;
        let store = LfsStore {
            url: format!("{base}/lfs"),
            token_url: format!("{base}/token"),
            client_id: "id".into(),
            client_secret: "s".into(),
            client: reqwest::Client::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let mut files = Vec::new();
        for i in 0..25 {
            let local = dir.path().join(format!("{i}"));
            std::fs::write(&local, vec![i as u8; 3 << 20]).unwrap();
            files.push((format!("submissions/x/07_fig_setup/{i}.jpg"), local));
        }
        // A duplicate photo is sent once; a CSV is not tracked.
        files.push((
            "submissions/x/07_fig_setup/dup.jpg".into(),
            files[0].1.clone(),
        ));
        let csv = dir.path().join("csv");
        std::fs::write(&csv, b"a,b\n").unwrap();
        files.push(("submissions/x/a.csv".into(), csv));
        let pats = patterns("# c\nsubmissions/**/*.jpg filter=lfs diff=lfs\n*.csv text\n");

        let out = store.store(files, &pats).await.unwrap();

        let (oid, _) = digest(&dir.path().join("0")).unwrap();
        assert_eq!(out[0].1, pointer(&oid, 3 << 20));
        assert_eq!(out[25].1, out[0].1);
        assert_eq!(out[26].1, b"a,b\n");
        let s = seen.lock().unwrap();
        assert_eq!(s.batch_sizes, [20, 5]);
        assert_eq!(s.tokens, 2, "one token per batch");
        assert_eq!(s.puts.len(), 25);
        assert_eq!(s.verified.len(), 25);
        for (oid, _, length, chunked, ok) in &s.puts {
            assert!(ok, "sha256 of {oid}");
            assert_eq!(length.as_deref(), Some("3145728"));
            assert!(!chunked);
        }
        let without = s.puts.iter().filter(|p| !p.1).count();
        assert_eq!(without, 12, "10 + 2 odd objects went to another host");
    }

    async fn store_one(faults: usize) -> (Result<(), String>, Shared) {
        let (base, seen) = fake().await;
        seen.lock().unwrap().verify_faults = faults;
        let store = LfsStore {
            url: format!("{base}/lfs"),
            token_url: format!("{base}/token"),
            client_id: "id".into(),
            client_secret: "s".into(),
            client: reqwest::Client::new(),
        };
        let dir = tempfile::tempdir().unwrap();
        let local = dir.path().join("a");
        std::fs::write(&local, b"photo").unwrap();
        let files = vec![("submissions/x/07_fig_setup/a.jpg".to_string(), local)];
        let pats = patterns("submissions/**/*.jpg filter=lfs\n");
        let out = store.store(files, &pats).await;
        (out.map(|_| ()).map_err(|e| e.to_string()), seen)
    }

    #[tokio::test]
    async fn a_server_error_is_tried_again() {
        // 3 verify calls answer 503, the 4th passes: the object is sent 4 times.
        let (out, seen) = store_one(3).await;
        assert_eq!(out, Ok(()));
        let s = seen.lock().unwrap();
        assert_eq!((s.puts.len(), s.verified.len()), (4, 1));
    }

    #[tokio::test]
    async fn a_server_error_that_stays_stops_the_upload() {
        let (out, seen) = store_one(9).await;
        assert_eq!(
            out,
            Err("LFS verify answered 503 Service Unavailable".into())
        );
        assert_eq!(seen.lock().unwrap().puts.len(), 4, "1 try and 3 more");
    }

    #[test]
    fn tracked_like_the_library() {
        let pats = patterns("submissions/**/*.webp filter=lfs\n*.tif filter=lfs\n");
        assert!(tracked("submissions/id/07_fig_setup/a-512.webp", &pats));
        assert!(tracked("x/y/b.tif", &pats));
        assert!(!tracked("submissions/id/a.csv", &pats));
        assert!(tracked("submissions/a.webp", &pats), "a/**/b matches a/b");
    }
}
