//! The routes over HTTP, against a fake GitHub, a fake LFS server and a fake
//! raw.githubusercontent.com. The cases come from the tests of the former
//! Python backend (`tests/test_contribution_api.py`, branch `python-backend`).

use super::*;
use crate::validate::tests::{Kit, NAME, col, data, example, kit, starter};
use crate::{github, lfs};
use base64::Engine;
use reqwest::multipart::{Form as Upload, Part};
use std::sync::atomic::AtomicUsize;

const PULL_URL: &str = "https://github.com/o/r/pull/7";
const ADA: [(&str, &str); 3] = [
    ("name", "Ada Tester"),
    ("email", "ada@example.org"),
    ("institution", "Lab"),
];

/// The fake raw.githubusercontent.com: the files of tests/data.
#[derive(Default)]
struct Raw {
    loads: AtomicUsize,
    down: AtomicBool,
    /// A test that holds `write` blocks each answer.
    gate: tokio::sync::RwLock<()>,
    /// A test that holds `write` blocks each answer with the Database CSV.
    dataset_gate: tokio::sync::RwLock<()>,
}

struct Site {
    url: String,
    github: github::tests::Shared,
    lfs: Option<lfs::tests::Shared>,
    raw: Arc<Raw>,
    http: reqwest::Client,
    /// The temporary folders of the requests and of the jobs.
    tmp: tempfile::TempDir,
    /// A test that holds its `lock` stops a job before its photo conversion.
    photo_gate: Arc<PhotoGate>,
}

async fn listen() -> (tokio::net::TcpListener, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    (listener, url)
}

/// The service with a token and fakes behind it. `edit` changes the settings.
async fn site(with_lfs: bool, edit: impl FnOnce(&mut Config)) -> Site {
    let (listener, github_url) = listen().await;
    let github = github::tests::serve(listener);
    let attributes = include_bytes!("../../gitattributes");
    let content = base64::engine::general_purpose::STANDARD.encode(attributes);
    let file = json!({"type": "file", "content": content});
    let attributes = (".gitattributes".to_string(), file);
    github.lock().unwrap().contents.extend([attributes]);

    let raw = Arc::new(Raw::default());
    let (listener, raw_url) = listen().await;
    let serve = async |State(raw): State<Arc<Raw>>, uri: axum::http::Uri| {
        raw.loads.fetch_add(1, Ordering::SeqCst);
        let _open = raw.gate.read().await;
        let _dataset = match uri.path().ends_with(validate::DATABASE_CSV) {
            true => Some(raw.dataset_gate.read().await),
            false => None,
        };
        let path = uri.path().strip_prefix("/owner/name/main/data/");
        match (raw.down.load(Ordering::SeqCst), path) {
            (false, Some(path)) => std::fs::read(data().join(path)).unwrap().into_response(),
            _ => StatusCode::NOT_FOUND.into_response(),
        }
    };
    let raw_app = Router::new().fallback(serve).with_state(raw.clone());
    tokio::spawn(async move { axum::serve(listener, raw_app).await.unwrap() });

    let mut lfs_seen = None;
    let mut store = None;
    if with_lfs {
        let (base, seen) = lfs::tests::fake().await;
        lfs_seen = Some(seen);
        store = Some(LfsStore {
            url: format!("{base}/lfs"),
            token_url: format!("{base}/token"),
            client_id: "id".into(),
            client_secret: "s".into(),
            client: reqwest::Client::new(),
        });
    }
    let tmp = tempfile::tempdir().unwrap();
    let mut config = Config {
        repo: "owner/name".into(),
        base: "main".into(),
        dataset_path: "data/ModernMasonryDatabase_EIA_Database.csv".into(),
        reviewers: Vec::new(),
        max_open: 25,
        limits: Limits::default(),
        github: Some(GitHub::new("owner/name", Some("t"), None, &github_url).unwrap()),
        lfs: store,
        raw_url,
        dataset_ttl: Duration::from_secs(600),
        tmp: tmp.path().to_path_buf(),
        decode_once: false,
        photo_gate: Default::default(),
    };
    edit(&mut config);
    let photo_gate = config.photo_gate.clone();
    let (listener, url) = listen().await;
    let service = router(config).into_make_service_with_connect_info::<SocketAddr>();
    tokio::spawn(async move { axum::serve(listener, service).await.unwrap() });
    Site {
        url,
        github,
        lfs: lfs_seen,
        raw,
        http: reqwest::Client::new(),
        tmp,
        photo_gate,
    }
}

/// The form of the Submit page: one `files` part per file, under a top folder.
fn form(bundle: &Kit, fields: &[(&str, &str)]) -> Upload {
    let mut form = Upload::new();
    for (path, data) in bundle {
        let part = Part::bytes(data.clone()).file_name(format!("masonry_walls/{path}"));
        form = form.part("files", part);
    }
    for (k, v) in fields {
        form = form.text(k.to_string(), v.to_string());
    }
    form
}

impl Site {
    async fn post(&self, route: &str, form: Upload) -> (u16, Value) {
        let r = self.http.post(format!("{}{route}", self.url));
        let r = r.multipart(form).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    async fn get(&self, route: &str) -> (u16, Value) {
        let r = self.http.get(format!("{}{route}", self.url));
        let r = r.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap())
    }

    /// The answer of the job, when it is done: (`status`, `result`).
    async fn done(&self, job: &str) -> (u16, Value) {
        for _ in 0..4000 {
            let (status, body) = self.get(&format!("/contributions/jobs/{job}")).await;
            assert_eq!((status, &body["job"]), (200, &json!(job)));
            if body["state"] == "done" {
                let status = body["status"].as_u64().unwrap() as u16;
                return (status, body["result"].clone());
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the job did not end")
    }

    /// Poll until the job has this state.
    async fn wait_for(&self, job: &str, state: &str) {
        for _ in 0..4000 {
            let (_, body) = self.get(&format!("/contributions/jobs/{job}")).await;
            if body["state"] == state {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the job is not {state}")
    }

    /// `POST /contributions`. For an upload that passes the intake (202),
    /// the answer of its job: the status and the body that the route gave
    /// before the jobs.
    async fn contribute(&self, form: Upload) -> (u16, Value) {
        let (status, body) = self.post("/contributions", form).await;
        if status != 202 {
            return (status, body);
        }
        assert_eq!(body["state"], "queued", "{body}");
        self.done(body["job"].as_str().unwrap()).await
    }

    /// The id of the job of a contribution that passes the intake.
    async fn queue(&self) -> String {
        let (status, body) = self.post("/contributions", form(&starter(), &ADA)).await;
        assert_eq!(status, 202, "{body}");
        body["job"].as_str().unwrap().to_string()
    }

    /// `POST /validate` of a valid bundle: the body without `upload`, and the
    /// ticket (16 random bytes in URL-safe base64).
    async fn checked(&self, bundle: &Kit) -> (Value, String) {
        let (status, mut body) = self.post("/validate", form(bundle, &[])).await;
        assert_eq!(status, 200, "{body}");
        let ticket = body.as_object_mut().unwrap().remove("upload");
        let ticket = ticket.expect("a ticket").as_str().unwrap().to_string();
        let safe = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        assert!(ticket.len() == 22 && ticket.chars().all(safe), "{ticket}");
        (body, ticket)
    }

    /// The number of temporary folders that exist.
    fn folders(&self) -> usize {
        std::fs::read_dir(self.tmp.path()).unwrap().count()
    }

    /// "METHOD path" of each request that writes to GitHub.
    fn writes(&self) -> Vec<String> {
        let stub = self.github.lock().unwrap();
        let writes = stub.seen.iter().filter(|r| r.method != "GET");
        writes.map(|r| format!("{} {}", r.method, r.path)).collect()
    }

    /// Path -> content of the files of the tree requests.
    fn committed(&self) -> HashMap<String, String> {
        let stub = self.github.lock().unwrap();
        let trees = stub.seen.iter().filter(|r| r.path.ends_with("/git/trees"));
        trees
            .flat_map(|r| r.body["tree"].as_array().unwrap().clone())
            .map(|e| {
                let text = |k: &str| e[k].as_str().unwrap().to_string();
                (text("path"), text("content"))
            })
            .collect()
    }
}

fn messages(body: &Value) -> Vec<&str> {
    let issues = body["issues"].as_array().unwrap().iter();
    issues.map(|i| i["message"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_valid_submission_opens_a_pull_request() {
    let s = site(false, |_| {}).await;
    let (body, _) = s.checked(&starter()).await;
    assert_eq!(body, json!({"valid": true, "issues": []}));
    assert_eq!(s.writes(), [""; 0]);

    // Without Git LFS, a photo is skipped with a warning and not committed.
    let mut bundle = starter();
    let photo = format!("07_fig_setup/fig_setup_{NAME}.jpg");
    bundle.insert(photo.clone(), b"\xff\xd8".to_vec());
    let (status, body) = s.contribute(form(&bundle, &ADA)).await;
    assert_eq!(status, 201, "{body}");
    let id = body["id"].as_str().unwrap();
    assert!(id.contains("-ada-tester-"), "{id}");
    assert_eq!(body["url"], PULL_URL);
    assert_eq!(body["valid"], true);
    let skipped = json!([{
        "message": "Skipped: this upload does not take this file", "file": photo,
        "row": null, "column": null, "value": null, "severity": "warning",
    }]);
    assert_eq!(body["issues"], skipped);
    let repo = "/repos/owner/name";
    let writes = ["/git/trees", "/git/commits", "/git/refs", "/pulls"];
    assert_eq!(s.writes(), writes.map(|w| format!("POST {repo}{w}")));
    let files = s.committed();
    assert_eq!(files.len(), starter().len());
    let prefix = format!("submissions/{id}/");
    assert!(files.keys().all(|p| p.starts_with(&prefix)), "{files:?}");
    let curve = format!("{prefix}02_fd_curve/fd_curve_{NAME}.csv");
    assert_eq!(files[&curve].as_bytes(), starter()[&curve[prefix.len()..]]);
    let stub = s.github.lock().unwrap();
    let pull = stub.seen.iter().find(|r| r.path == format!("{repo}/pulls"));
    let pull = &pull.unwrap().body;
    assert_eq!(pull["base"], "main");
    assert_eq!(pull["head"], format!("contrib/{id}"));
    assert_eq!(pull["title"], "Data contribution: Ada Tester (Lab)");
}

#[tokio::test]
async fn an_invalid_submission_gives_the_issues_and_writes_nothing() {
    let s = site(false, |_| {}).await;
    let mut row = example();
    row[col("N_id")] = "999".into();
    let bundle = kit(&[row]);
    let (status, body) = s.post("/validate", form(&bundle, &[])).await;
    assert_eq!((status, &body["valid"]), (200, &json!(false)));
    let found = body["issues"].clone();
    assert!(messages(&body).iter().any(|m| m.contains("N_id")), "{body}");

    let (status, body) = s.contribute(form(&bundle, &ADA)).await;
    assert_eq!(status, 422, "{body}");
    assert_eq!(body, json!({"valid": false, "issues": found}));
    assert_eq!(s.writes(), [""; 0]);

    // An intake error stops the request before the validator: no job.
    let mut bundle = starter();
    bundle.insert("notes.docx".into(), b"x".to_vec());
    let (status, body) = s.post("/contributions", form(&bundle, &ADA)).await;
    assert_eq!(status, 422, "{body}");
    assert_eq!(
        messages(&body),
        ["Unexpected file: not part of the template"]
    );
    assert_eq!(s.writes(), [""; 0]);
}

#[tokio::test]
async fn no_credentials_closes_contributions_only() {
    let s = site(false, |c| c.github = None).await;
    let (status, body) = s.post("/validate", form(&starter(), &[])).await;
    assert_eq!((status, &body["valid"]), (200, &json!(true)));
    let (status, body) = s.post("/contributions", form(&starter(), &ADA)).await;
    let closed = json!({"detail": "Contributions are not open yet"});
    assert_eq!((status, body), (503, closed));
}

#[tokio::test]
async fn photos_go_to_lfs_and_the_commit_holds_pointers() {
    let s = site(true, |c| c.reviewers = vec!["alice".into()]).await;
    let mut row = example();
    row[col("Crack measurements")] = "DIC".into();
    let mut bundle = kit(&[row]);
    let jpeg = crate::photos::tests::jpeg(64, 32, 1);
    let mut png = std::io::Cursor::new(Vec::new());
    let image = image::RgbaImage::new(40, 20);
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    bundle.insert(format!("07_fig_setup/fig_setup_{NAME}.JPG"), jpeg.clone());
    bundle.insert(
        format!("10_fig_cracks/fig_cracks_{NAME}.png"),
        png.into_inner(),
    );
    let (body, _) = s.checked(&bundle).await;
    assert_eq!(body, json!({"valid": true, "issues": []}));

    let (status, body) = s.contribute(form(&bundle, &ADA)).await;
    assert_eq!(status, 201, "{body}");
    let prefix = format!("submissions/{}/", body["id"].as_str().unwrap());
    let files = s.committed();
    let mut photos: Vec<&str> = files
        .keys()
        .filter(|p| p.contains("/fig_"))
        .map(|p| &p[prefix.len()..])
        .collect();
    photos.sort();
    let expected = [
        format!("07_fig_setup/fig_setup_{NAME}-1920.webp"),
        format!("07_fig_setup/fig_setup_{NAME}-512.webp"),
        format!("07_fig_setup/fig_setup_{NAME}.jpg"),
        format!("10_fig_cracks/fig_cracks_{NAME}-1920.webp"),
        format!("10_fig_cracks/fig_cracks_{NAME}-512.webp"),
        format!("10_fig_cracks/fig_cracks_{NAME}.png"),
    ];
    assert_eq!(photos, expected);
    // Each photo is a pointer to an object that the LFS server got.
    let seen = s.lfs.as_ref().unwrap().lock().unwrap();
    let sent: Vec<&str> = seen.puts.iter().map(|p| p.0.as_str()).collect();
    for path in &expected {
        let pointer = &files[&format!("{prefix}{path}")];
        let oid = pointer.split("oid sha256:").nth(1).unwrap();
        assert!(sent.contains(&&oid[..64]), "{path}: {pointer}");
    }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("p"), &jpeg).unwrap();
    let (oid, size) = lfs::digest(&dir.path().join("p")).unwrap();
    let pointer = String::from_utf8(lfs::pointer(&oid, size)).unwrap();
    assert_eq!(files[&format!("{prefix}{}", expected[2])], pointer);
    assert!(seen.puts.iter().all(|p| p.4), "sha256 of each object");
    assert_eq!(
        s.writes().last().unwrap(),
        "POST /repos/owner/name/pulls/7/requested_reviewers"
    );
}

#[tokio::test]
async fn requests_are_limited() {
    let s = site(false, |_| {}).await;
    let (status, body) = s.get("/limits").await;
    let limits =
        json!({"max_files": 5000, "max_file_bytes": 1 << 30, "max_total_bytes": 2u64 << 30});
    assert_eq!((status, body), (200, limits));
    let empty = json!({"valid": false, "issues": [{
        "message": "No files to submit", "file": null, "row": null,
        "column": null, "value": null, "severity": "error",
    }]});
    for _ in 0..29 {
        // No body at all: an empty form.
        let r = s
            .http
            .post(format!("{}/validate", s.url))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.json::<Value>().await.unwrap(), empty);
    }
    let limited = json!({"detail": "Too many requests. Try again later."});
    assert_eq!(
        s.post("/validate", Upload::new()).await,
        (429, limited.clone())
    );
    assert_eq!(s.get("/limits").await, (429, limited.clone()));
    // Another client, by the last X-Forwarded-For entry.
    let other = s.http.get(format!("{}/limits", s.url));
    let other = other.header("x-forwarded-for", "10.0.0.1, 10.0.0.2");
    assert_eq!(other.send().await.unwrap().status(), 200);
    // The other routes are not limited.
    assert_eq!(s.get("/healthz").await, (200, json!({"status": "ok"})));
    let (status, body) = s.get("/").await;
    assert_eq!((status, &body["name"]), (200, &json!("eesd-import")));
    assert_eq!(s.get("/nope").await, (404, json!({"detail": "Not Found"})));
    let not_allowed = json!({"detail": "Method Not Allowed"});
    assert_eq!(s.get("/validate").await, (405, not_allowed));
}

#[tokio::test]
async fn large_bodies_and_large_files_are_refused() {
    let s = site(false, |c| {
        c.limits.max_file_bytes = 100;
        c.limits.max_total_bytes = 150;
    })
    .await;
    let max = 150 + (1 << 20);
    let too_large = json!({"detail": format!("Upload too large (max {max} bytes)")});
    let big = Kit::from([("a.csv".to_string(), vec![b'x'; 2 << 20])]);
    assert_eq!(
        s.post("/validate", form(&big, &[])).await,
        (413, too_large.clone())
    );
    // Without a Content-Length: refused when the body passes the limit.
    let boundary = "b";
    let head =
        "--b\r\nContent-Disposition: form-data; name=\"files\"; filename=\"x/a.csv\"\r\n\r\n";
    let chunks = (0..25).map(move |i| match i {
        0 => head.as_bytes().to_vec(),
        24 => b"\r\n--b--\r\n".to_vec(),
        _ => vec![b'x'; 60_000],
    });
    let stream = futures_util::stream::iter(chunks.map(Ok::<_, std::io::Error>));
    let r = s.http.post(format!("{}/validate", s.url));
    let r = r.header(
        "content-type",
        format!("multipart/form-data; boundary={boundary}"),
    );
    let r = r
        .body(reqwest::Body::wrap_stream(stream))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 413);
    assert_eq!(r.json::<Value>().await.unwrap(), too_large);

    // The caps on the files: the body is read to its end, then refused.
    let file = |n: usize| ("a.csv".to_string(), vec![b'x'; n]);
    let (status, body) = s
        .post("/validate", form(&Kit::from([file(101)]), &[]))
        .await;
    let detail = "File too large: masonry_walls/a.csv (max 100 bytes)";
    assert_eq!((status, body), (400, json!({"detail": detail})));
    let two = Kit::from([file(80), ("b.csv".to_string(), vec![b'x'; 80])]);
    let (status, body) = s.post("/validate", form(&two, &[])).await;
    let detail = "Upload too large (max 150 bytes)";
    assert_eq!((status, body.clone()), (400, json!({"detail": detail})));
    // The contributor is checked before the files.
    let (status, wrong) = s.post("/contributions", form(&two, &[("name", "A")])).await;
    assert_eq!(status, 422);
    assert_eq!(wrong["detail"][0]["loc"], json!(["email"]));
    assert_eq!(
        s.post("/contributions", form(&two, &ADA)).await,
        (400, body)
    );
    // A `files` field that is not a file.
    let text = Upload::new().text("files", "x");
    let detail = json!({"detail": "Field 'files' must hold file uploads"});
    assert_eq!(s.post("/validate", text).await, (400, detail));
}

#[tokio::test]
async fn the_dataset_is_cached_and_a_failed_refresh_keeps_it() {
    let s = site(false, |c| c.dataset_ttl = Duration::ZERO).await;
    s.raw.down.store(true, Ordering::SeqCst);
    // No copy yet: the files cannot be checked.
    let (status, body) = s.post("/validate", form(&starter(), &[])).await;
    let detail = "The files cannot be checked now. Try again later.";
    assert_eq!((status, body), (503, json!({"detail": detail})));
    let (status, body) = s.contribute(form(&starter(), &ADA)).await;
    let detail = "Could not open the review request. Nothing was submitted.";
    assert_eq!((status, body), (502, json!({"detail": detail})));
    assert_eq!(s.writes(), [""; 0]);

    s.raw.down.store(false, Ordering::SeqCst);
    assert_eq!(s.post("/validate", form(&starter(), &[])).await.0, 200);
    s.raw.down.store(true, Ordering::SeqCst);
    let (status, body) = s.post("/validate", form(&starter(), &[])).await;
    assert_eq!((status, &body["valid"]), (200, &json!(true)));

    // Within the time to live, the two files are read once.
    let s = site(false, |_| {}).await;
    for _ in 0..2 {
        assert_eq!(s.post("/validate", form(&starter(), &[])).await.0, 200);
    }
    assert_eq!(s.raw.loads.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_full_queue_and_too_many_contributions_are_refused() {
    let s = site(false, |c| c.max_open = 1).await;
    s.github.lock().unwrap().open = vec!["contrib/x".into(), "other".into()];
    let (status, body) = s.contribute(form(&starter(), &ADA)).await;
    let detail = "Too many contributions wait for review. Try again later.";
    assert_eq!((status, body), (429, json!({"detail": detail})));
    assert_eq!(s.writes(), [""; 0]);
    s.github.lock().unwrap().open.clear();
    // The refused one counts: 9 more pass, then the client is over 10 an hour.
    for _ in 0..9 {
        assert_eq!(s.contribute(form(&starter(), &ADA)).await.0, 201);
    }
    let (status, body) = s.post("/contributions", form(&starter(), &ADA)).await;
    let detail = "Too many contributions from you. Try again later.";
    assert_eq!((status, body), (429, json!({"detail": detail})));
}

// ---- The jobs ----

#[tokio::test]
async fn post_answers_202_then_the_job_is_done_with_the_201_body() {
    let s = site(false, |_| {}).await;
    let (status, body) = s.post("/contributions", form(&starter(), &ADA)).await;
    let job = body["job"].as_str().unwrap().to_string();
    assert_eq!(
        (status, &body),
        (202, &json!({"job": job, "state": "queued"}))
    );
    // 16 random bytes in URL-safe base64.
    let safe = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    assert!(job.len() == 22 && job.chars().all(safe), "{job}");
    let (status, result) = s.done(&job).await;
    assert_eq!(status, 201, "{result}");
    let id = result["id"].as_str().unwrap();
    assert!(id.contains("-ada-tester-"), "{id}");
    let created = json!({"valid": true, "issues": [], "id": id, "url": PULL_URL});
    assert_eq!(result, created);
    assert_eq!(s.folders(), 0, "the job removed its folder");
    assert_eq!(s.writes().len(), 4);

    // The polls do not count for the request limit (30 in 60 s).
    let done = json!({"job": job, "state": "done", "status": 201, "result": created});
    for _ in 0..40 {
        let poll = s.get(&format!("/contributions/jobs/{job}")).await;
        assert_eq!(poll, (200, done.clone()));
    }
    assert_eq!(s.get("/limits").await.0, 200);
    assert_ne!(s.queue().await, job);

    let missing = json!({"detail": "No such job"});
    assert_eq!(s.get("/contributions/jobs/nope").await, (404, missing));
}

#[tokio::test]
async fn a_job_that_fails_is_done_with_422_or_502_and_removes_its_folder() {
    let s = site(false, |_| {}).await;
    let mut row = example();
    row[col("N_id")] = "999".into();
    let job = {
        let upload = form(&kit(&[row]), &ADA);
        let (status, body) = s.post("/contributions", upload).await;
        assert_eq!(status, 202, "{body}");
        body["job"].as_str().unwrap().to_string()
    };
    let (status, result) = s.done(&job).await;
    assert_eq!((status, &result["valid"]), (422, &json!(false)));
    assert!(messages(&result).iter().any(|m| m.contains("N_id")));
    assert_eq!(s.writes(), [""; 0]);
    assert_eq!(s.folders(), 0);

    // GitHub refuses the branch: no pull request.
    let refused = json!({"message": "Validation Failed"});
    s.github.lock().unwrap().faults = vec![("/git/refs", 422, vec![], refused)];
    let job = s.queue().await;
    let detail = "Could not open the review request. Nothing was submitted.";
    assert_eq!(s.done(&job).await, (502, json!({"detail": detail})));
    let writes = s.writes();
    assert!(writes.last().unwrap().starts_with("DELETE "), "{writes:?}");
    assert!(!writes.iter().any(|w| w.ends_with("/pulls")), "{writes:?}");
    assert_eq!(s.folders(), 0);
}

#[tokio::test]
async fn a_second_job_is_queued_while_the_first_runs() {
    let s = site(false, |_| {}).await;
    let hold = s.raw.gate.write().await;
    let first = s.queue().await;
    s.wait_for(&first, "running").await;
    let second = s.queue().await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    let poll = async |job: &str| s.get(&format!("/contributions/jobs/{job}")).await;
    let running = json!({"job": first, "state": "running"});
    assert_eq!(poll(&first).await, (200, running));
    let queued = json!({"job": second, "state": "queued"});
    assert_eq!(poll(&second).await, (200, queued));
    assert_eq!(s.folders(), 2, "one folder for each live job");
    drop(hold);
    assert_eq!(s.done(&first).await.0, 201);
    assert_eq!(s.done(&second).await.0, 201);
    assert_eq!(s.folders(), 0);
}

/// Each check loads the References CSV, then the Database CSV (no cache
/// here). The fake holds the Database CSV, so the loads tell how many checks
/// have started.
#[tokio::test]
async fn two_checks_run_at_a_time_and_the_third_waits() {
    let s = site(false, |c| c.dataset_ttl = Duration::ZERO).await;
    let loads = || s.raw.loads.load(Ordering::SeqCst);
    let hold = s.raw.dataset_gate.write().await;
    let post = || s.post("/validate", form(&starter(), &[]));
    let control = async {
        // The first check waits for the Database CSV (loads 1 and 2). The
        // second has its References CSV (load 3) and waits for the first.
        for _ in 0..4000 {
            if loads() == 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        // The third check has no permit: it loads nothing.
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(loads(), 3, "the third check started");
        drop(hold);
    };
    let (first, second, third, ()) = tokio::join!(post(), post(), post(), control);
    for (status, body) in [first, second, third] {
        assert_eq!((status, &body["valid"]), (200, &json!(true)), "{body}");
    }
    assert_eq!(loads(), 6, "the third check ran after the first two");
}

/// The photo conversion of a job takes every permit: a check that comes
/// then waits for its end. There is no cache here, so a check that starts
/// loads the References CSV.
#[tokio::test]
async fn a_check_waits_while_a_photo_conversion_runs() {
    let s = site(true, |c| c.dataset_ttl = Duration::ZERO).await;
    let loads = || s.raw.loads.load(Ordering::SeqCst);
    let mut bundle = starter();
    let photo = format!("07_fig_setup/fig_setup_{NAME}.jpg");
    bundle.insert(photo, crate::photos::tests::jpeg(64, 32, 1));
    let hold = s.photo_gate.lock.write().await;
    let (status, body) = s.post("/contributions", form(&bundle, &ADA)).await;
    assert_eq!(status, 202, "{body}");
    let job = body["job"].as_str().unwrap();
    // The job has done its check (loads 1 and 2), and has the permits of its
    // photo conversion.
    for _ in 0..4000 {
        if s.photo_gate.arrived.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(s.photo_gate.arrived.load(Ordering::SeqCst), 1);
    assert_eq!(loads(), 2);
    let control = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(loads(), 2, "a check started beside the conversion");
        drop(hold);
    };
    let check = s.post("/validate", form(&starter(), &[]));
    let ((status, body), ()) = tokio::join!(check, control);
    assert_eq!((status, &body["valid"]), (200, &json!(true)), "{body}");
    assert_eq!(loads(), 4, "the check ran after the conversion");
    assert_eq!(s.done(job).await.0, 201);
}

#[tokio::test]
async fn over_the_waiting_cap_is_429_and_does_not_count_as_an_attempt() {
    let s = site(false, |_| {}).await;
    let hold = s.raw.gate.write().await;
    // One job runs and 5 wait.
    let mut jobs = Vec::new();
    for _ in 0..6 {
        jobs.push(s.queue().await);
    }
    let (status, body) = s.post("/contributions", form(&starter(), &ADA)).await;
    let detail = "Too many submissions wait on the server. Try again later.";
    assert_eq!((status, body), (429, json!({"detail": detail})));
    assert_eq!(s.folders(), 6, "the refused upload left no folder");
    drop(hold);
    for job in &jobs {
        assert_eq!(s.done(job).await.0, 201);
    }
    assert_eq!(s.folders(), 0);
    // 6 attempts counted, not 7: 4 more pass, then the client is at 10.
    for _ in 0..4 {
        let job = s.queue().await;
        assert_eq!(s.done(&job).await.0, 201);
    }
    let (status, body) = s.post("/contributions", form(&starter(), &ADA)).await;
    let detail = "Too many contributions from you. Try again later.";
    assert_eq!((status, body), (429, json!({"detail": detail})));
}

#[tokio::test]
async fn a_job_that_panics_is_done_with_502_and_a_job_expires() {
    let jobs = Jobs::new(JOB_TTL);
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().to_path_buf();
    let id = jobs.start(&mut jobs.live(), dir, async { panic!("in the job") });
    let state = async |jobs: &Jobs, id: &str| {
        loop {
            let body = jobs.get(id).unwrap();
            if body["state"] == "done" {
                return body;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let body = state(&jobs, &id).await;
    let (status, result) = failure();
    assert_eq!(
        (&body["status"], &body["result"]),
        (&json!(status), &result)
    );
    assert!(!folder.exists(), "the folder is removed after a panic");
    // The slot is free again.
    let next = jobs.start(&mut jobs.live(), tempfile::tempdir().unwrap(), async {
        (201, json!({}))
    });
    assert_eq!(state(&jobs, &next).await["status"], 201);

    let jobs = Jobs::new(Duration::ZERO);
    let work = async { (201, json!({})) };
    let id = jobs.start(&mut jobs.live(), tempfile::tempdir().unwrap(), work);
    while jobs
        .table
        .lock()
        .unwrap()
        .get(&id)
        .is_some_and(|j| !matches!(j, Job::Done { .. }))
    {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(jobs.get(&id).is_none(), "a job past its time to live");
}

// ---- The kept uploads ----

/// The form of a contribution that sends a ticket in place of the files.
fn with_ticket(ticket: &str, fields: &[(&str, &str)]) -> Upload {
    form(&Kit::new(), fields).text("upload", ticket.to_string())
}

fn gone() -> Value {
    json!({"detail": "The checked files are no longer on the server. Send them again."})
}

#[tokio::test]
async fn validate_keeps_a_valid_upload_and_its_ticket_submits_it_once() {
    let s = site(false, |_| {}).await;
    // An invalid upload: no ticket, and nothing is kept.
    let mut row = example();
    row[col("N_id")] = "999".into();
    let (status, body) = s.post("/validate", form(&kit(&[row]), &[])).await;
    assert_eq!((status, &body["valid"]), (200, &json!(false)));
    assert!(body.get("upload").is_none(), "{body}");
    assert_eq!(s.folders(), 0);

    // A valid upload with a warning of the intake (the photo, without Git
    // LFS) and one of the validator (the new value).
    let mut row = example();
    row[col("Unit type")] = "XYZ".into();
    let mut bundle = kit(&[row]);
    let photo = format!("07_fig_setup/fig_setup_{NAME}.jpg");
    bundle.insert(photo, b"\xff\xd8".to_vec());
    let (report, ticket) = s.checked(&bundle).await;
    assert_eq!(report["valid"], true);
    assert_eq!(report["issues"].as_array().unwrap().len(), 2, "{report}");
    assert_eq!(s.folders(), 1, "the folder of the upload is kept");

    // Refused before the ticket is used: the files stay.
    let (status, wrong) = s
        .post("/contributions", with_ticket(&ticket, &[("name", "A")]))
        .await;
    assert_eq!(status, 422);
    assert_eq!(wrong["detail"][0]["loc"], json!(["email"]));
    let both = form(&starter(), &ADA).text("upload", ticket.clone());
    let detail = json!({"detail": "Send 'upload' or 'files', not both"});
    assert_eq!(s.post("/contributions", both).await, (400, detail));
    assert_eq!(s.folders(), 1);
    assert_eq!(s.writes(), [""; 0]);

    // The answers are those of the same files in the request.
    let (status, body) = s.post("/contributions", with_ticket(&ticket, &ADA)).await;
    let job = body["job"].as_str().unwrap().to_string();
    assert_eq!(
        (status, &body),
        (202, &json!({"job": job, "state": "queued"}))
    );
    let (status, kept) = s.done(&job).await;
    assert_eq!(status, 201, "{kept}");
    assert_eq!(s.folders(), 0, "the job removed the kept folder");
    let files = s.committed();
    let (status, sent) = s.contribute(form(&bundle, &ADA)).await;
    assert_eq!(status, 201, "{sent}");
    let id = kept["id"].as_str().unwrap();
    assert!(id.contains("-ada-tester-"), "{id}");
    assert_ne!(kept["id"], sent["id"]);
    let created = |issues: &Value, id: &Value| json!({"valid": true, "issues": issues, "id": id, "url": PULL_URL});
    assert_eq!(kept, created(&report["issues"], &kept["id"]));
    assert_eq!(sent, created(&report["issues"], &sent["id"]));
    // The same files in the two commits, each under its own id.
    let relative = |id: &Value| {
        let prefix = format!("submissions/{}/", id.as_str().unwrap());
        let all = s.committed();
        let own = all.into_iter().filter(|(p, _)| p.starts_with(&prefix));
        own.map(|(p, text)| (p[prefix.len()..].to_string(), text))
            .collect::<HashMap<_, _>>()
    };
    assert_eq!(files.len(), bundle.len() - 1);
    assert_eq!(relative(&kept["id"]), relative(&sent["id"]));

    // A ticket works once.
    let again = s.post("/contributions", with_ticket(&ticket, &ADA)).await;
    assert_eq!(again, (409, gone()));
}

#[tokio::test]
async fn an_unknown_ticket_is_409_and_does_not_count_as_an_attempt() {
    let s = site(false, |_| {}).await;
    for ticket in ["", "nope", "AAAAAAAAAAAAAAAAAAAAAA"] {
        let unknown = s.post("/contributions", with_ticket(ticket, &ADA)).await;
        assert_eq!(unknown, (409, gone()));
    }
    assert_eq!(s.folders(), 0);
    // A contribution with a ticket counts as one with files: 10 pass, then
    // the client is over 10 an hour. The 3 refused ones did not count.
    for _ in 0..5 {
        let (_, ticket) = s.checked(&starter()).await;
        assert_eq!(s.contribute(with_ticket(&ticket, &ADA)).await.0, 201);
        assert_eq!(s.contribute(form(&starter(), &ADA)).await.0, 201);
    }
    // Over the limit, the ticket is not used: the files stay.
    let (_, ticket) = s.checked(&starter()).await;
    let (status, body) = s.post("/contributions", with_ticket(&ticket, &ADA)).await;
    let detail = "Too many contributions from you. Try again later.";
    assert_eq!((status, body), (429, json!({"detail": detail})));
    assert_eq!(s.folders(), 1);
}

#[tokio::test]
async fn a_third_kept_upload_removes_the_oldest_and_a_failed_job_removes_its_folder() {
    let s = site(false, |_| {}).await;
    let (_, first) = s.checked(&starter()).await;
    let (_, second) = s.checked(&starter()).await;
    assert_eq!(s.folders(), 2);
    let (_, third) = s.checked(&starter()).await;
    assert_eq!(s.folders(), 2, "the folder of the oldest upload is removed");
    let evicted = s.post("/contributions", with_ticket(&first, &ADA)).await;
    assert_eq!(evicted, (409, gone()));
    assert_eq!(s.contribute(with_ticket(&third, &ADA)).await.0, 201);
    assert_eq!(s.folders(), 1);

    // GitHub refuses the branch: the job fails and removes the kept folder.
    let refused = json!({"message": "Validation Failed"});
    s.github.lock().unwrap().faults = vec![("/git/refs", 422, vec![], refused)];
    let (status, body) = s.contribute(with_ticket(&second, &ADA)).await;
    let detail = "Could not open the review request. Nothing was submitted.";
    assert_eq!((status, body), (502, json!({"detail": detail})));
    assert_eq!(s.folders(), 0);
}

#[tokio::test]
async fn a_kept_upload_expires_and_its_folder_is_removed() {
    let keep = |uploads: &Arc<Uploads>| {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_path_buf();
        (uploads.keep(dir, Vec::new(), Vec::new()), folder)
    };
    // Within the time to live, the ticket gives the upload, once.
    let uploads = Uploads::new(UPLOAD_TTL);
    assert_eq!(UPLOAD_TTL, Duration::from_secs(30 * 60));
    let (ticket, folder) = keep(&uploads);
    let kept = uploads.take(&ticket).expect("a kept upload");
    assert_eq!(kept.dir.path(), folder);
    assert!(folder.exists() && uploads.take(&ticket).is_none());

    // Past it, the ticket is unknown and the folder is removed.
    let uploads = Uploads::new(Duration::ZERO);
    let (ticket, folder) = keep(&uploads);
    assert!(uploads.take(&ticket).is_none(), "an upload past its time");
    assert!(!folder.exists());
    // Also when no request comes: the task of the upload removes it.
    let (_, folder) = keep(&uploads);
    let removed = async {
        while folder.exists() {
            tokio::task::yield_now().await;
        }
    };
    let waited = tokio::time::timeout(Duration::from_secs(10), removed).await;
    assert!(waited.is_ok(), "the folder of an expired upload stays");
}

/// The `detail` of pydantic 2 for the same input (`e.json(include_url=False)`
/// in the image of the former Python backend).
#[test]
fn contributor_errors_are_those_of_pydantic() {
    let from = |pairs: &[(&str, &str)]| {
        contributor(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    };
    let missing =
        |key: &str| json!({"type": "missing", "loc": [key], "msg": "Field required", "input": {}});
    let all = json!([missing("name"), missing("email"), missing("institution")]);
    assert_eq!(from(&[("orcid", " ")]).err().unwrap(), all);

    let long = "x".repeat(201);
    let errors = from(&[("name", "  "), ("email", "a@b"), ("institution", &long)]);
    let email = r"^[^@\s]+@[^@\s]+\.[^@\s]+$";
    assert_eq!(
        errors.err().unwrap(),
        json!([
            {"type": "string_too_short", "loc": ["name"], "input": "  ",
             "msg": "String should have at least 1 character", "ctx": {"min_length": 1}},
            {"type": "string_pattern_mismatch", "loc": ["email"], "input": "a@b",
             "msg": format!("String should match pattern '{email}'"), "ctx": {"pattern": email}},
            {"type": "string_too_long", "loc": ["institution"], "input": long,
             "msg": "String should have at most 200 characters", "ctx": {"max_length": 200}},
        ])
    );

    let note = "n".repeat(2001);
    let fields = [
        ("name", "a\nb"),
        ("email", "a@b.."),
        ("institution", "Lab"),
        ("orcid", "1234"),
        ("note", &note),
    ];
    let orcid = r"^\d{4}-\d{4}-\d{4}-\d{3}[\dX]$";
    assert_eq!(
        from(&fields).err().unwrap(),
        json!([
            {"type": "string_pattern_mismatch", "loc": ["name"], "input": "a\nb",
             "msg": r"String should match pattern '^[^\r\n]+$'", "ctx": {"pattern": r"^[^\r\n]+$"}},
            {"type": "string_pattern_mismatch", "loc": ["orcid"], "input": "1234",
             "msg": format!("String should match pattern '{orcid}'"), "ctx": {"pattern": orcid}},
            {"type": "string_too_long", "loc": ["note"], "input": note,
             "msg": "String should have at most 2000 characters", "ctx": {"max_length": 2000}},
        ])
    );

    // One JSON field `contributor`.
    let json_field = |text: &str| from(&[("contributor", text), ("name", "ignored")]);
    let errors = json_field(r#"{"name": 5, "email": "ab", "institution": "Lab", "note": null}"#);
    assert_eq!(
        errors.err().unwrap(),
        json!([
            {"type": "string_type", "loc": ["name"], "msg": "Input should be a valid string", "input": 5},
            {"type": "string_too_short", "loc": ["email"], "input": "ab",
             "msg": "String should have at least 3 characters", "ctx": {"min_length": 3}},
        ])
    );
    let detail = json_field("[1]").err().unwrap();
    assert_eq!(detail, "Field 'contributor' must hold a JSON object");
    assert!(json_field("nope").err().unwrap().is_string());
    for bad in [
        "a b@c.org",
        "@b.org",
        "a@b@c.org",
        "a@.b",
        &format!("{}@b.org", "x".repeat(250)),
    ] {
        let errors = from(&[("name", "A"), ("email", bad), ("institution", "Lab")]);
        assert_eq!(errors.err().unwrap()[0]["loc"], json!(["email"]), "{bad}");
    }

    let fields = [
        ("name", " A "),
        ("email", " a@b.c "),
        ("institution", "L\u{2028}b"),
        ("orcid", "0000-0000-0000-000X"),
        ("note", " hi\nyou "),
    ];
    let c = from(&fields).ok().unwrap();
    assert_eq!(
        (c.name.as_str(), c.email.as_str(), c.institution.as_str()),
        ("A", "a@b.c", "L\u{2028}b")
    );
    assert_eq!(
        (c.orcid.as_deref(), c.note.as_deref()),
        (Some("0000-0000-0000-000X"), Some("hi\nyou"))
    );
}

#[test]
fn slug_and_date() {
    assert_eq!(slug("  Zoë O'Brien & Co. "), "zoe-o-brien-co");
    assert_eq!(slug("日本"), "contribution");
    assert_eq!(civil(0), "1970-01-01");
    assert_eq!(civil(20_797), "2026-12-10");
}
