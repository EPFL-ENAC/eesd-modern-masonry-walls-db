//! The contribution API of the EESD site, in Rust: an experiment to measure
//! memory, time and image size against the Python backend (see README.md).
//!
//!     eesd-import [PORT]
//!     eesd-import validate FOLDER DATASET.csv [REFERENCES.csv]
//!     eesd-import web PHOTO WIDTH OUT.webp
//!
//! The settings come from the environment, with the names of the Python
//! backend (`modernmasonrydatabase/config.py`), in upper case.

mod api;
mod github;
mod lfs;
mod photos;
mod upload;
mod validate;

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use upload::Limits;

fn stop(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(2)
}

/// The value of a setting; an empty one counts as not set. The name matches
/// in any case, as in the Python backend (dynaconf): `github_token` is
/// `GITHUB_TOKEN`.
fn var(key: &str) -> Option<String> {
    let named = |(name, _): &(std::ffi::OsString, _)| {
        name.to_str().is_some_and(|n| n.eq_ignore_ascii_case(key))
    };
    let (_, value) = std::env::vars_os().find(named)?;
    value.into_string().ok().filter(|v| !v.is_empty())
}

fn text(key: &str, default: &str) -> String {
    var(key).unwrap_or_else(|| default.into())
}

fn number<T: std::str::FromStr>(key: &str, default: T) -> T {
    match var(key).map(|v| v.parse()) {
        None => default,
        Some(Ok(n)) => n,
        Some(Err(_)) => stop(format!("{key} must be a number")),
    }
}

/// The contributions repository, or None when no credentials are set.
fn github(repo: &str) -> Option<github::GitHub> {
    let app = [
        "GITHUB_APP_ID",
        "GITHUB_APP_PRIVATE_KEY",
        "GITHUB_APP_INSTALLATION_ID",
    ]
    .map(var);
    let token = var("GITHUB_TOKEN");
    let app = match app {
        [Some(app_id), Some(private_key), Some(_)] => Some(github::AppAuth {
            app_id,
            private_key,
            installation_id: number("GITHUB_APP_INSTALLATION_ID", 0),
        }),
        [None, None, None] if token.is_none() => return None,
        [None, None, None] => None,
        _ => stop(
            "GITHUB_APP_ID, GITHUB_APP_PRIVATE_KEY and GITHUB_APP_INSTALLATION_ID go together"
                .into(),
        ),
    };
    let gh = github::GitHub::new(repo, token.as_deref(), app, &github::api_url());
    Some(gh.unwrap_or_else(|e| stop(format!("GitHub: {e}"))))
}

/// The LFS store of the data repository, or None when no LFS client
/// credentials are set.
fn lfs() -> Option<lfs::LfsStore> {
    Some(lfs::LfsStore {
        client_id: var("LFS_CLIENT_ID")?,
        client_secret: var("LFS_CLIENT_SECRET")?,
        url: text(
            "LFS_URL",
            "https://enac-it-git-lfs.epfl.ch/api/EPFL-ENAC/eesd-modern-masonry-walls-data",
        ),
        token_url: text(
            "LFS_TOKEN_URL",
            "https://enac-it-sso2.epfl.ch/realms/EPFL/protocol/openid-connect/token",
        ),
        // HTTP/1.1 only, as the Python client (httpx without `http2=True`).
        client: reqwest::Client::builder()
            .http1_only()
            .timeout(Duration::from_secs(600))
            .build()
            .unwrap(),
    })
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let port = match args[..] {
        ["validate", ..] => {
            let rest: Vec<String> = args[1..].iter().map(|a| a.to_string()).collect();
            std::process::exit(validate::cli(&rest))
        }
        // One web version, to compare with Pillow's.
        ["web", photo, width, out] => {
            let width = width.parse().expect("WIDTH");
            let webp = photos::web_version(Path::new(photo), width, &mut Default::default());
            std::fs::write(out, webp.unwrap()).unwrap();
            return;
        }
        [] => 8000,
        [port] => match port.parse::<u16>() {
            Ok(port) => port,
            Err(_) => stop("usage: eesd-import [PORT] | validate ... | web PHOTO WIDTH OUT".into()),
        },
        _ => stop("usage: eesd-import [PORT] | validate ... | web PHOTO WIDTH OUT".into()),
    };
    let defaults = Limits::default();
    let repo = text(
        "CONTRIBUTIONS_REPO",
        "EPFL-ENAC/eesd-modern-masonry-walls-data",
    );
    let reviewers = text("CONTRIBUTIONS_REVIEWERS", "");
    let config = api::Config {
        github: github(&repo),
        repo,
        base: text("CONTRIBUTIONS_BASE", "dev"),
        dataset_path: text(
            "DATASET_PATH",
            "data/ModernMasonryDatabase_EIA_Database.csv",
        ),
        reviewers: reviewers
            .split(',')
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect(),
        max_open: number("CONTRIBUTIONS_MAX_OPEN", 25),
        limits: Limits {
            max_files: number("CONTRIBUTIONS_MAX_FILES", defaults.max_files),
            max_file_bytes: number("CONTRIBUTIONS_MAX_FILE_BYTES", defaults.max_file_bytes),
            max_total_bytes: number("CONTRIBUTIONS_MAX_TOTAL_BYTES", defaults.max_total_bytes),
        },
        lfs: lfs(),
        // Not a setting of the Python backend: the benchmark and the tests
        // read the dataset from a local stub.
        raw_url: text("GITHUB_RAW_URL", "https://raw.githubusercontent.com"),
        dataset_ttl: Duration::from_secs(600),
        // TMPDIR, else /tmp.
        tmp: std::env::temp_dir(),
        decode_once: var("WEB_DECODE").as_deref() == Some("once"),
    };
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .unwrap_or_else(|e| stop(format!("port {port}: {e}")));
    let service = api::router(config).into_make_service_with_connect_info::<SocketAddr>();
    axum::serve(listener, service).await.unwrap();
}
