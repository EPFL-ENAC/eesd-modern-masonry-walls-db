//! The import path of the EESD contribution API, in Rust: an experiment to
//! measure memory and time against the Python backend (see README.md).
//!
//!     eesd-import PORT
//!     eesd-import validate FOLDER DATASET.csv [REFERENCES.csv]
//!
//! POST /contributions and POST /validate take the request of the site's
//! Submit page: multipart form fields `name`, `email`, `institution`
//! (`orcid`, `note` optional) and `files` parts (one per file, or one
//! archive). The commit step writes the files and pointers to COMMIT_DIR.

mod github;
mod lfs;
mod photos;
mod upload;
mod validate;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use axum::extract::{DefaultBodyLimit, Multipart, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufWriter};
use unicode_normalization::UnicodeNormalization;

use lfs::LfsStore;
use photos::{Error, PHOTO_FOLDERS, PHOTO_TYPES, Timing, WEB_WIDTHS, is_photo};
use upload::{BundleError, Issue, Limits};

const GITATTRIBUTES: &str = include_str!("../gitattributes");
const LIFTED: u64 = 4 << 30;
const FOLDER: &str = "submissions";
const ALLOW: [&str; 8] = [
    "ModernMasonryDatabase_EIA_Database.csv",
    "01_references/ModernMasonryDatabase_EIA_References.csv",
    "README.txt",
    "02_fd_curve/*.csv",
    "03_envelope_Pavia/*.csv",
    "04_envelope_EPFL/*.csv",
    "05_bilinear_curve_Pavia/*.csv",
    "06_bilinear_curve_EPFL/*.csv",
];

struct App {
    limits: Limits,
    allow: Vec<String>,
    patterns: Vec<String>,
    lfs: LfsStore,
    commit_dir: PathBuf,
    /// Decode each photo once for both web versions (512 px from the 1920 px
    /// one). Off by default: the Python backend decodes once per width.
    decode_once: bool,
}

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| {
        eprintln!("{key} is not set");
        std::process::exit(2)
    })
}

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    if std::env::args().nth(1).as_deref() == Some("validate") {
        let args: Vec<String> = args.skip(1).collect();
        std::process::exit(validate::cli(&args));
    }
    if let (Some(cmd), Some(photo), Some(width), Some(out)) =
        (args.next(), args.next(), args.next(), args.next())
    {
        // eesd-import web PHOTO WIDTH OUT.webp: one web version, to compare.
        assert_eq!(cmd, "web", "usage: eesd-import PORT | web PHOTO WIDTH OUT");
        let webp = photos::web_version(
            Path::new(&photo),
            width.parse().unwrap(),
            &mut Timing::default(),
        );
        std::fs::write(out, webp.unwrap()).unwrap();
        return;
    }
    let port = std::env::args().nth(1).unwrap_or_else(|| "8000".into());
    let mut limits = Limits::default();
    let mut body_max = limits.max_total_bytes + (1 << 20);
    match std::env::var("BENCH_LIMITS").as_deref() {
        Ok("default") | Err(_) => {}
        Ok("lifted") => {
            limits = Limits {
                max_files: 100_000,
                max_file_bytes: LIFTED,
                max_total_bytes: LIFTED,
            };
            body_max = LIFTED;
        }
        Ok(other) => panic!("BENCH_LIMITS must be default or lifted, not {other:?}"),
    }
    let gitattributes = match std::env::var("GITATTRIBUTES") {
        Ok(path) => std::fs::read_to_string(path).expect("GITATTRIBUTES"),
        Err(_) => GITATTRIBUTES.to_string(),
    };
    let mut allow: Vec<String> = ALLOW.iter().map(|s| s.to_string()).collect();
    for d in PHOTO_FOLDERS {
        allow.extend(PHOTO_TYPES.iter().map(|t| format!("{d}/*.{t}")));
    }
    let app = Arc::new(App {
        limits,
        allow,
        patterns: lfs::patterns(&gitattributes),
        lfs: LfsStore {
            url: env("LFS_URL"),
            token_url: env("LFS_TOKEN_URL"),
            client_id: env("LFS_CLIENT_ID"),
            client_secret: env("LFS_CLIENT_SECRET"),
            client: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(600))
                .build()
                .unwrap(),
        },
        commit_dir: std::env::var("COMMIT_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| std::env::temp_dir().join("eesd-import-commits")),
        decode_once: std::env::var("WEB_DECODE").as_deref() == Ok("once"),
    });
    let router = Router::new()
        .route("/validate", post(validate))
        .route("/contributions", post(contribute))
        .layer(DefaultBodyLimit::max(body_max as usize))
        .with_state(app);
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}"))
        .await
        .unwrap();
    axum::serve(listener, router).await.unwrap();
}

fn detail(status: StatusCode, message: impl Into<Value>) -> Response {
    (status, Json(json!({"detail": message.into()}))).into_response()
}

fn report(issues: &[Issue]) -> Value {
    let valid = !issues.iter().any(|i| i.severity == "error");
    json!({"valid": valid, "issues": issues})
}

/// The form fields, and each `files` part spooled to a file in `dir`.
/// Refuses past the caps while the parts arrive.
async fn spool(
    mut form: Multipart,
    dir: &Path,
    limits: Limits,
) -> Result<(HashMap<String, String>, Vec<(String, PathBuf)>), Response> {
    let mut fields = HashMap::new();
    let mut parts = Vec::new();
    let mut total = 0u64;
    let bad = |e: axum::extract::multipart::MultipartError| detail(e.status(), e.body_text());
    let refuse = |m: String| detail(StatusCode::BAD_REQUEST, m);
    while let Some(mut field) = form.next_field().await.map_err(bad)? {
        let key = field.name().unwrap_or_default().to_string();
        let Some(name) = field.file_name().map(str::to_string) else {
            fields.insert(key, field.text().await.map_err(bad)?);
            continue;
        };
        if key != "files" {
            return Err(refuse("Field 'files' must hold file uploads".into()));
        }
        if parts.len() >= limits.max_files {
            let n = limits.max_files;
            return Err(refuse(format!(
                "Too many files. Maximum number of files is {n}."
            )));
        }
        let path = dir.join(format!("part-{}", parts.len()));
        let mut out = BufWriter::with_capacity(
            1 << 20,
            tokio::fs::File::create(&path)
                .await
                .map_err(|e| detail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?,
        );
        let mut size = 0u64;
        while let Some(chunk) = field.chunk().await.map_err(bad)? {
            size += chunk.len() as u64;
            if size > limits.max_file_bytes {
                return Err(refuse(format!(
                    "File too large: {name} (max {} bytes)",
                    limits.max_file_bytes
                )));
            }
            if total + size > limits.max_total_bytes {
                return Err(refuse(format!(
                    "Upload too large (max {} bytes)",
                    limits.max_total_bytes
                )));
            }
            out.write_all(&chunk)
                .await
                .map_err(|e| detail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        }
        out.flush()
            .await
            .map_err(|e| detail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        total += size;
        parts.push((name, path));
    }
    Ok((fields, parts))
}

/// Spool and read the upload: the bundle and the intake issues.
async fn read(
    app: &App,
    form: Multipart,
    dir: &Path,
) -> Result<(HashMap<String, String>, upload::Bundle, Vec<Issue>), Response> {
    let start = Instant::now();
    let (fields, parts) = spool(form, dir, app.limits).await?;
    let spooled = start.elapsed();
    let (allow, limits, d) = (app.allow.clone(), app.limits, dir.to_path_buf());
    let read = tokio::task::spawn_blocking(move || upload::read_upload(parts, &allow, limits, &d))
        .await
        .expect("read_upload panicked");
    eprintln!(
        "timing: spool {spooled:?}, extract {:?}",
        start.elapsed() - spooled
    );
    match read {
        Ok((bundle, issues)) => Ok((fields, bundle, issues)),
        Err(BundleError(m)) => Err(detail(StatusCode::BAD_REQUEST, m)),
    }
}

fn request_dir() -> std::io::Result<tempfile::TempDir> {
    tempfile::Builder::new().prefix("contrib-").tempdir()
}

/// Checks the upload. The CSV checker of `mmw_data` is not ported: only the
/// intake checks (paths, caps, template, duplicates) run.
async fn validate(State(app): State<Arc<App>>, form: Multipart) -> Response {
    let dir = request_dir().expect("TMPDIR");
    match read(&app, form, dir.path()).await {
        Ok((_, _, issues)) => Json(report(&issues)).into_response(),
        Err(r) => r,
    }
}

async fn contribute(State(app): State<Arc<App>>, form: Multipart) -> Response {
    let dir = request_dir().expect("TMPDIR");
    let (fields, bundle, issues) = match read(&app, form, dir.path()).await {
        Ok(read) => read,
        Err(r) => return r,
    };
    let person = match contributor(&fields) {
        Ok(p) => p,
        Err(m) => return detail(StatusCode::UNPROCESSABLE_ENTITY, m),
    };
    if issues.iter().any(|i| i.severity == "error") {
        return (StatusCode::UNPROCESSABLE_ENTITY, Json(report(&issues))).into_response();
    }
    match submit(&app, bundle, &person, dir.path()).await {
        Ok(id) => {
            let mut body = report(&issues);
            body["id"] = json!(id);
            body["url"] = json!(format!("local:contrib/{id}"));
            (StatusCode::CREATED, Json(body)).into_response()
        }
        Err(e) => {
            eprintln!("contribution submit failed: {e}");
            detail(
                StatusCode::BAD_GATEWAY,
                "Could not open the review request. Nothing was submitted.",
            )
        }
    }
}

/// Web versions, LFS upload, then the commit stand-in.
async fn submit(
    app: &App,
    bundle: upload::Bundle,
    person: &HashMap<&str, String>,
    dir: &Path,
) -> Result<String, Error> {
    let id = format!(
        "{}-{}-{:06x}",
        today(),
        slug(&person["name"]),
        fastrand::u32(..1 << 24)
    );
    let start = Instant::now();
    let (d, once) = (dir.to_path_buf(), app.decode_once);
    let (bundle, timing) =
        tokio::task::spawn_blocking(move || with_web_versions(bundle, &d, once)).await??;
    let photos = start.elapsed();
    for (p, _) in &bundle {
        if is_photo(p) && !lfs::tracked(&format!("{FOLDER}/id/{p}"), &app.patterns) {
            return Err(format!("no LFS pattern of .gitattributes tracks {p}").into());
        }
    }
    let files = bundle
        .into_iter()
        .map(|(p, l)| (format!("{FOLDER}/{id}/{p}"), l))
        .collect();
    let files = app.lfs.store(files, &app.patterns).await?;
    let stored = start.elapsed() - photos;
    // Stand-in for the commit and pull request: the files of the commit
    // (CSVs, README, pointers) go to COMMIT_DIR/<branch>/.
    let root = app.commit_dir.join(format!("contrib/{id}"));
    for (path, data) in files {
        let out = root.join(path);
        tokio::fs::create_dir_all(out.parent().unwrap()).await?;
        tokio::fs::write(out, data).await?;
    }
    eprintln!(
        "timing: photos {photos:?} ({timing:?}), hash+lfs {stored:?}, commit {:?}",
        start.elapsed() - photos - stored
    );
    Ok(id)
}

/// The bundle with each photo extension in lower case and its web versions
/// beside it. One photo at a time: its web versions go to disk before the
/// next one is decoded.
fn with_web_versions(
    bundle: upload::Bundle,
    dir: &Path,
    once: bool,
) -> Result<(upload::Bundle, Timing), Error> {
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

/// The fields of `enacit4r_contrib.pipeline.Contributor`, checked the same
/// way; a blank optional field is absent.
fn contributor(fields: &HashMap<String, String>) -> Result<HashMap<&'static str, String>, String> {
    let get = |k: &str| {
        fields
            .get(k)
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    };
    let one_line = |v: &str, max: usize| v.chars().count() <= max && !v.contains(['\r', '\n']);
    let mut out = HashMap::new();
    for key in ["name", "institution"] {
        match get(key) {
            Some(v) if one_line(&v, 200) => out.insert(key, v),
            _ => {
                return Err(format!(
                    "Field '{key}' is required: one line, at most 200 characters"
                ));
            }
        };
    }
    let email = get("email").unwrap_or_default();
    let ok = email.len() <= 254
        && !email.contains(char::is_whitespace)
        && matches!(email.split_once('@'), Some((l, d)) if !l.is_empty() && !d.contains('@')
            && d.rsplit_once('.').is_some_and(|(a, b)| !a.is_empty() && !b.is_empty()));
    if !ok {
        return Err("Field 'email' must be an email address".into());
    }
    out.insert("email", email);
    if let Some(orcid) = get("orcid") {
        let b = orcid.as_bytes();
        let digits = |r: std::ops::Range<usize>| b[r].iter().all(u8::is_ascii_digit);
        let ok = b.len() == 19
            && [4, 9, 14].iter().all(|&i| b[i] == b'-')
            && digits(0..4)
            && digits(5..9)
            && digits(10..14)
            && digits(15..18)
            && (b[18].is_ascii_digit() || b[18] == b'X');
        if !ok {
            return Err("Field 'orcid' must look like 0000-0000-0000-0000".into());
        }
        out.insert("orcid", orcid);
    }
    if let Some(note) = get("note") {
        if note.chars().count() > 2000 {
            return Err("Field 'note' must have at most 2000 characters".into());
        }
        out.insert("note", note);
    }
    Ok(out)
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
mod tests {
    use super::*;

    #[test]
    fn slug_and_date() {
        assert_eq!(slug("  Zoë O'Brien & Co. "), "zoe-o-brien-co");
        assert_eq!(slug("日本"), "contribution");
        assert_eq!(civil(0), "1970-01-01");
        assert_eq!(civil(20_797), "2026-12-10");
    }

    #[test]
    fn contributor_fields() {
        let f = |pairs: &[(&str, &str)]| {
            contributor(
                &pairs
                    .iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            )
        };
        let ok = [("name", "A"), ("email", "a@b.org"), ("institution", "Lab")];
        assert!(f(&ok).is_ok());
        assert!(f(&[("name", "A"), ("email", "a@b"), ("institution", "Lab")]).is_err());
        assert!(f(&[("name", ""), ("email", "a@b.org"), ("institution", "Lab")]).is_err());
        let mut with_orcid = ok.to_vec();
        with_orcid.push(("orcid", "0000-0002-1825-009X"));
        assert!(f(&with_orcid).is_ok());
        with_orcid.push(("orcid", "1234"));
        assert!(f(&with_orcid).is_err());
    }
}
