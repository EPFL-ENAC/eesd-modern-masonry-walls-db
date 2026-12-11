//! Read a browser upload (loose files, .zip, .tar.gz) into a bundle on disk.
//!
//! Same rules as `enacit4r_contrib.bundle.read_upload`: the upload is
//! untrusted, and its paths become paths in a git commit.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::Serialize;

pub const MAX_FILE_BYTES: u64 = 1 << 30; // one file, or one archive before extraction
pub const MAX_TOTAL_BYTES: u64 = 2 << 30; // all files, after extraction
const JUNK_NAMES: [&str; 3] = [".DS_Store", "Thumbs.db", "desktop.ini"];

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_files: 5000,
            max_file_bytes: MAX_FILE_BYTES,
            max_total_bytes: MAX_TOTAL_BYTES,
        }
    }
}

/// The whole upload is refused; the message is shown to the user.
#[derive(Debug, PartialEq)]
pub struct BundleError(pub String);

/// One problem, in the format of `enacit4r_contrib.issues.Issue`.
#[derive(Clone, Debug, Serialize)]
pub struct Issue {
    pub message: String,
    pub file: Option<String>,
    pub row: Option<u32>,
    pub column: Option<String>,
    pub value: Option<String>,
    pub severity: &'static str,
}

impl Issue {
    pub fn error(message: &str, file: Option<&str>) -> Self {
        Issue {
            message: message.into(),
            file: file.map(Into::into),
            row: None,
            column: None,
            value: None,
            severity: "error",
        }
    }
}

/// The accepted files: (relative path, local file), in upload order.
pub type Bundle = Vec<(String, PathBuf)>;

/// Read each part (name, spooled file) into `dir`. A loose file stays where
/// it was spooled; an archive is expanded one entry at a time, then removed.
pub fn read_upload(
    parts: Vec<(String, PathBuf)>,
    allow: &[String],
    skip: &[String],
    ignore_case: bool,
    limits: Limits,
    dir: &Path,
) -> Result<(Bundle, Vec<Issue>), BundleError> {
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    let mut total = 0u64;
    for (name, spooled) in parts {
        let lower = name.to_lowercase();
        let archive =
            lower.ends_with(".zip") || lower.ends_with(".tar.gz") || lower.ends_with(".tgz");
        if !archive {
            let size = std::fs::metadata(&spooled)
                .map_err(|_| BundleError(format!("Could not read {name}")))?
                .len();
            accept(&name, None, size, &spooled, &mut files, &mut total, limits)?;
            continue;
        }
        let bad = || BundleError(format!("Could not read archive {name}"));
        let mut add = |path: &str, stream: &mut dyn Read| {
            let limit = limits.max_file_bytes.min(limits.max_total_bytes - total) + 1;
            if skipped(&safe_path(path)?) {
                return Ok(());
            }
            if files.len() >= limits.max_files {
                return Err(too_many(limits));
            }
            // An opaque name: two paths that differ only in case stay two files.
            let (mut out, local) = tempfile::NamedTempFile::new_in(dir)
                .and_then(|f| f.keep().map_err(|e| e.error))
                .map_err(|_| bad())?;
            let size = io::copy(&mut stream.take(limit), &mut out).map_err(|_| bad())?;
            out.flush().map_err(|_| bad())?;
            accept(
                path,
                Some(&name),
                size,
                &local,
                &mut files,
                &mut total,
                limits,
            )
        };
        let file = File::open(&spooled).map_err(|_| bad())?;
        if lower.ends_with(".zip") {
            let mut zip = zip::ZipArchive::new(file).map_err(|_| bad())?;
            for i in 0..zip.len() {
                let mut entry = zip.by_index(i).map_err(|_| bad())?;
                // A symbolic link is skipped, as in a tar.
                if entry.is_dir() || entry.is_symlink() {
                    continue;
                }
                let path = entry.name().map_err(|_| bad())?.into_owned();
                add(&path, &mut entry)?;
            }
        } else {
            let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
            for entry in tar.entries().map_err(|_| bad())? {
                let mut entry = entry.map_err(|_| bad())?;
                let kind = entry.header().entry_type();
                if !(kind.is_file() || kind.is_contiguous()) {
                    continue;
                }
                let path = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
                add(&path, &mut entry)?;
            }
        }
        // The archive is expanded: free its disk space now.
        let _ = std::fs::remove_file(&spooled);
    }

    let files = strip_top_folder(files);
    let mut bundle = Bundle::new();
    let mut issues = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let matches = |path: &str, globs: &[String]| match ignore_case {
        true => globs
            .iter()
            .any(|g| fnmatch(&path.to_lowercase(), &g.to_lowercase())),
        false => globs.iter().any(|g| fnmatch(path, g)),
    };
    for (path, local) in files {
        if !seen.insert(path.clone()) {
            issues.push(Issue::error("Duplicate file", Some(&path)));
        } else if matches(&path, skip) {
            issues.push(Issue {
                severity: "warning",
                ..Issue::error("Skipped: this upload does not take this file", Some(&path))
            });
        } else if !matches(&path, allow) {
            issues.push(Issue::error(
                "Unexpected file: not part of the template",
                Some(&path),
            ));
        } else {
            bundle.push((path, local));
        }
    }
    if bundle.is_empty() {
        issues.push(Issue::error("No files to submit", None));
    }
    Ok((bundle, issues))
}

fn too_many(limits: Limits) -> BundleError {
    BundleError(format!("Too many files (max {})", limits.max_files))
}

/// Check one file against the caps and add it. `archive` is set for an
/// archive entry, whose size was read with a one-byte margin.
fn accept(
    name: &str,
    archive: Option<&str>,
    size: u64,
    local: &Path,
    files: &mut Vec<(String, PathBuf)>,
    total: &mut u64,
    limits: Limits,
) -> Result<(), BundleError> {
    let path = safe_path(name)?;
    if archive.is_none() {
        if skipped(&path) {
            return Ok(());
        }
        if files.len() >= limits.max_files {
            return Err(too_many(limits));
        }
    }
    if size > limits.max_file_bytes {
        return Err(BundleError(format!(
            "File too large: {path} (max {} bytes)",
            limits.max_file_bytes
        )));
    }
    *total += size;
    if *total > limits.max_total_bytes {
        return Err(BundleError(format!(
            "Upload too large (max {} bytes)",
            limits.max_total_bytes
        )));
    }
    files.push((path, local.to_path_buf()));
    Ok(())
}

/// macOS and Windows junk: `__MACOSX/`, `.DS_Store`, `._x`...
fn skipped(path: &str) -> bool {
    let base = path.rsplit('/').next().unwrap_or("");
    path.split('/').any(|s| s == "__MACOSX") || JUNK_NAMES.contains(&base) || base.starts_with("._")
}

pub fn safe_path(name: &str) -> Result<String, BundleError> {
    let path = name.strip_prefix("./").unwrap_or(name);
    if path.starts_with('/')
        || path.contains('\\')
        || path.contains('\0')
        || path
            .split('/')
            .any(|s| s.is_empty() || s == "." || s == "..")
    {
        return Err(BundleError(format!("Unsafe path: {}", py_repr(name))));
    }
    Ok(path.to_string())
}

/// Python's `repr` of a text: single quotes, or double quotes when the text
/// has a single quote and no double one. A character over U+007F stays as it
/// is (Python escapes the ones that do not print).
fn py_repr(text: &str) -> String {
    let quote = match text.contains('\'') && !text.contains('"') {
        true => '"',
        false => '\'',
    };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out += "\\\\",
            '\n' => out += "\\n",
            '\r' => out += "\\r",
            '\t' => out += "\\t",
            c if c == quote => out.extend(['\\', c]),
            c if c < ' ' || c == '\x7f' => out += &format!("\\x{:02x}", c as u32),
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn strip_top_folder(files: Vec<(String, PathBuf)>) -> Vec<(String, PathBuf)> {
    let top = |p: &str| p.split_once('/').map(|(t, _)| t.to_string());
    let first = files.first().and_then(|(p, _)| top(p));
    if first.is_none() || files.iter().any(|(p, _)| top(p) != first) {
        return files;
    }
    files
        .into_iter()
        .map(|(p, l)| (p.split_once('/').unwrap().1.to_string(), l))
        .collect()
}

/// Python's `fnmatch.fnmatchcase`: `*` matches any text, `/` included; `?`
/// one character; `[abc]`, `[a-z]`, `[!abc]` one character of a set.
pub fn fnmatch(name: &str, pattern: &str) -> bool {
    let (n, p): (Vec<char>, Vec<char>) = (name.chars().collect(), pattern.chars().collect());
    // Iterative glob match with backtracking to the last `*`.
    let (mut i, mut j) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while i < n.len() {
        if j < p.len() && p[j] == '*' {
            star = Some((j, i));
            j += 1;
            continue;
        }
        if j < p.len() {
            let step = match p[j] {
                '?' => Some(1),
                '[' => class(&p[j..], n[i]),
                c if c == n[i] => Some(1),
                _ => None,
            };
            // A `[` that opens no class is a literal `[`.
            let step = match (p[j], step) {
                ('[', None) if class_end(&p[j..]).is_none() && n[i] == '[' => Some(1),
                _ => step,
            };
            if let Some(len) = step {
                i += 1;
                j += len;
                continue;
            }
        }
        match star {
            Some((sj, si)) => {
                star = Some((sj, si + 1));
                j = sj + 1;
                i = si + 1;
            }
            None => return false,
        }
    }
    p[j..].iter().all(|&c| c == '*')
}

/// Index of the `]` that closes the class starting at `p[0] == '['`.
fn class_end(p: &[char]) -> Option<usize> {
    let mut k = 1;
    if p.get(k) == Some(&'!') {
        k += 1;
    }
    if p.get(k) == Some(&']') {
        k += 1;
    }
    (k..p.len()).find(|&e| p[e] == ']')
}

/// The pattern length of the class at `p[0]` if it matches `c`.
fn class(p: &[char], c: char) -> Option<usize> {
    let end = class_end(p)?;
    let (negate, body) = match p[1] {
        '!' => (true, &p[2..end]),
        _ => (false, &p[1..end]),
    };
    let mut hit = false;
    let mut k = 0;
    while k < body.len() {
        if k + 2 < body.len() && body[k + 1] == '-' {
            hit |= body[k] <= c && c <= body[k + 2];
            k += 3;
        } else {
            hit |= body[k] == c;
            k += 1;
        }
    }
    (hit != negate).then_some(end + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn allow() -> Vec<String> {
        vec!["*.csv".into(), "07_fig_setup/*.jpg".into()]
    }

    fn part(dir: &Path, name: &str, data: &[u8]) -> (String, PathBuf) {
        let path = dir.join(format!("part-{}", fastrand::u64(..)));
        std::fs::write(&path, data).unwrap();
        (name.into(), path)
    }

    fn zip_part(dir: &Path, name: &str, entries: &[(&str, &[u8])]) -> (String, PathBuf) {
        let path = dir.join(format!("zip-{}", fastrand::u64(..)));
        let mut z = zip::ZipWriter::new(File::create(&path).unwrap());
        for (n, d) in entries {
            z.start_file(*n, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(d).unwrap();
        }
        z.finish().unwrap();
        (name.into(), path)
    }

    #[test]
    fn unsafe_paths_are_refused() {
        for bad in [
            "/etc/x.csv",
            "a/../b.csv",
            "a//b.csv",
            "a\\b.csv",
            "a/./b",
            "x\0.csv",
            "..",
        ] {
            assert!(safe_path(bad).is_err(), "{bad}");
        }
        assert_eq!(safe_path("./a/b.csv").unwrap(), "a/b.csv");
        // The message has Python's repr of the name.
        let message = |name: &str| safe_path(name).unwrap_err().0;
        assert_eq!(message("../a.csv"), "Unsafe path: '../a.csv'");
        assert_eq!(message("../it's"), r#"Unsafe path: "../it's""#);
        assert_eq!(message("../a\"b'c"), r#"Unsafe path: '../a"b\'c'"#);
        assert_eq!(
            message("a\\b\n\0\x7f\té"),
            r"Unsafe path: 'a\\b\n\x00\x7f\té'"
        );
    }

    #[test]
    fn unsafe_zip_entry_refuses_the_upload() {
        let dir = tempfile::tempdir().unwrap();
        let p = zip_part(dir.path(), "x.zip", &[("../evil.csv", b"x")]);
        let err =
            read_upload(vec![p], &allow(), &[], true, Limits::default(), dir.path()).unwrap_err();
        assert!(err.0.starts_with("Unsafe path"), "{err:?}");
    }

    #[test]
    fn zip_is_expanded_junk_skipped_top_folder_stripped() {
        let dir = tempfile::tempdir().unwrap();
        let p = zip_part(
            dir.path(),
            "n1.ZIP",
            &[
                ("n1/a.csv", b"1"),
                ("n1/07_fig_setup/X.JPG", b"2"),
                ("__MACOSX/n1/._a.csv", b"j"),
                ("n1/.DS_Store", b"j"),
                ("n1/other.txt", b"3"),
            ],
        );
        let (bundle, issues) = read_upload(
            vec![p.clone()],
            &allow(),
            &[],
            true,
            Limits::default(),
            dir.path(),
        )
        .unwrap();
        let paths: Vec<_> = bundle.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(paths, ["a.csv", "07_fig_setup/X.JPG"]);
        assert_eq!(std::fs::read(&bundle[1].1).unwrap(), b"2");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].file.as_deref(), Some("other.txt"));
        assert!(!p.1.exists(), "the archive is removed after expansion");
    }

    #[test]
    fn caps_are_enforced() {
        let dir = tempfile::tempdir().unwrap();
        let small = Limits {
            max_files: 2,
            max_file_bytes: 10,
            max_total_bytes: 15,
        };
        let three = vec![
            part(dir.path(), "a.csv", b"1"),
            part(dir.path(), "b.csv", b"1"),
            part(dir.path(), "c.csv", b"1"),
        ];
        let err = read_upload(three, &allow(), &[], true, small, dir.path()).unwrap_err();
        assert_eq!(err.0, "Too many files (max 2)");

        // An entry larger than the cap, whatever size the archive declares.
        let big = zip_part(dir.path(), "x.zip", &[("a.csv", &[b'x'; 11])]);
        let err = read_upload(vec![big], &allow(), &[], true, small, dir.path()).unwrap_err();
        assert_eq!(err.0, "File too large: a.csv (max 10 bytes)");

        let total = vec![
            part(dir.path(), "a.csv", &[b'x'; 8]),
            part(dir.path(), "b.csv", &[b'x'; 8]),
        ];
        let err = read_upload(total, &allow(), &[], true, small, dir.path()).unwrap_err();
        assert_eq!(err.0, "Upload too large (max 15 bytes)");
    }

    #[test]
    fn duplicates_and_no_files() {
        let dir = tempfile::tempdir().unwrap();
        let parts = vec![
            part(dir.path(), "a.csv", b"1"),
            part(dir.path(), "a.csv", b"2"),
        ];
        let (bundle, issues) =
            read_upload(parts, &allow(), &[], true, Limits::default(), dir.path()).unwrap();
        assert_eq!(bundle.len(), 1);
        assert_eq!(issues[0].message, "Duplicate file");
        let (_, issues) =
            read_upload(vec![], &allow(), &[], true, Limits::default(), dir.path()).unwrap();
        assert_eq!(issues[0].message, "No files to submit");
    }

    #[test]
    fn tar_gz_is_expanded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t");
        let gz = flate2::write::GzEncoder::new(File::create(&path).unwrap(), Default::default());
        let mut t = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(3);
        h.set_cksum();
        t.append_data(&mut h, "top/x.csv", &b"abc"[..]).unwrap();
        t.into_inner().unwrap().finish().unwrap();
        let (bundle, _) = read_upload(
            vec![("u.tgz".into(), path)],
            &allow(),
            &[],
            true,
            Limits::default(),
            dir.path(),
        )
        .unwrap();
        assert_eq!(bundle[0].0, "x.csv");
    }

    #[test]
    fn fnmatch_like_python() {
        assert!(fnmatch("02_fd_curve/x.csv", "02_fd_curve/*.csv"));
        assert!(fnmatch("a/b/c.csv", "*.csv")); // `*` crosses `/`
        assert!(!fnmatch("x.csvx", "*.csv"));
        assert!(fnmatch("submissions/id/07/a.jpg", "submissions/*/*.jpg"));
        assert!(fnmatch("a1", "a[0-9]"));
        assert!(!fnmatch("a1", "a[!0-9]"));
        assert!(fnmatch("a[", "a["));
        assert!(fnmatch("ab", "a?"));
    }
}
