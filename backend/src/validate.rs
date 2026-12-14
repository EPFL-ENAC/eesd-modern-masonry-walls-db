//! The submission validator: a port of `mmw_data.validate` (tools-0.4.1).
//!
//! `check_submission` gives the issues of the Python `check_submission`, in
//! the same order, for the same files. To stay equal on every input, the CSV
//! reader, `float()` and `str.strip()` follow Python, not the Rust defaults:
//! a blank line is a row (it counts in the row numbers), `1_000` and ` 1 `
//! are numbers, and `\x1c` to `\x1f` are white space.
//!
//! Where Python raises an exception (a lone carriage return in a CSV, a CSV
//! field over 131072 characters, a Git LFS pointer with a size over 4300
//! digits, a reference dataset without its columns),
//! `check_submission` returns `Err`.
//!
//! Columns are identified by index, never by name: the Pavia [VI] and EPFL
//! [VII] columns repeat names.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};

use crate::photos;
use crate::upload::Issue;

pub const DATABASE_CSV: &str = "ModernMasonryDatabase_EIA_Database.csv";
pub const REFERENCES_CSV: &str = "01_references/ModernMasonryDatabase_EIA_References.csv";
/// Curve folder -> file name stem, and the suffixes of its files.
const CURVE_FOLDERS: [(&str, &str, &[&str]); 5] = [
    ("02_fd_curve", "fd_curve", &[""]),
    ("03_envelope_Pavia", "envelope", &PAVIA),
    ("04_envelope_EPFL", "envelope", &EPFL),
    ("05_bilinear_curve_Pavia", "bilinear", &PAVIA),
    ("06_bilinear_curve_EPFL", "bilinear", &EPFL),
];
const PAVIA: [&str; 6] = [
    "neg",
    "pos",
    "neg_cycle1",
    "neg_cycle2",
    "pos_cycle1",
    "pos_cycle2",
];
const EPFL: [&str; 2] = ["neg", "pos"];
/// Photo folder -> file name stem: 07_fig_setup/fig_setup_<specimen>.jpg.
const PHOTO_FOLDERS: [(&str, &str); 4] = [
    ("07_fig_setup", "fig_setup"),
    ("08_fig_failmode", "fig_failmode"),
    ("09_fig_materials", "fig_mat"),
    ("10_fig_cracks", "fig_cracks"),
];
const PHOTO_TYPES: [&str; 3] = ["jpg", "jpeg", "png"];
const WEB_WIDTHS: [&str; 2] = ["512", "1920"];
const MAX_PHOTO_BYTES: u64 = 20 << 20;
/// The most bytes of a CSV that the validator reads. The largest CSV of the
/// dataset is 227 KB. The validator holds a CSV whole in memory, and a CSV of
/// hundreds of MiB takes the memory of the pod.
const MAX_CSV_BYTES: u64 = 16 << 20;
/// The most cells of a CSV of a submission. The largest CSV of the dataset
/// has 27 020 cells. A row and a cell each cost 24 bytes or more, so the
/// bytes alone are no limit: 16 MiB of `1,2` lines took 672 MiB.
const MAX_CSV_CELLS: usize = 1_000_000;
/// The most bytes of a Git LFS pointer: the validator reads a pointer whole.
/// A pointer of Git LFS is under 200 bytes.
const MAX_POINTER_BYTES: u64 = 1024;
/// The most issues that one file keeps. The list of issues is in memory, and
/// then in the answer: a curve CSV with an issue on each of 493 447 rows took
/// 304 MiB.
const MAX_ISSUES_PER_FILE: usize = 1000;
/// The most issues that a check keeps for all the files. An upload has up to
/// 5000 files: 4999 curves of 4 KB with 1001 issues each took 1864 MiB.
const MAX_ISSUES: usize = 10_000;
/// The upload globs without Git LFS: the photos are skipped with a warning.
pub const ALLOW: [&str; 8] = [
    DATABASE_CSV,
    REFERENCES_CSV,
    "README.txt",
    "02_fd_curve/*.csv",
    "03_envelope_Pavia/*.csv",
    "04_envelope_EPFL/*.csv",
    "05_bilinear_curve_Pavia/*.csv",
    "06_bilinear_curve_EPFL/*.csv",
];
pub const SKIP: [&str; 4] = [
    "07_fig_setup/*",
    "08_fig_failmode/*",
    "09_fig_materials/*",
    "10_fig_cracks/*",
];

/// The upload globs with Git LFS: `ALLOW` and the photos. Match them in any
/// case: cameras write .JPG.
pub fn allow_photos() -> Vec<String> {
    let mut out: Vec<String> = ALLOW.iter().map(|s| s.to_string()).collect();
    for (d, _) in PHOTO_FOLDERS {
        out.extend(PHOTO_TYPES.iter().map(|t| format!("{d}/*.{t}")));
    }
    out
}

const LFS_POINTER: &[u8] = b"version https://git-lfs.github.com/spec/v1\n";
/// Flag column (row-4 name) -> folders, one of which must hold a file.
const FLAGS: [(&str, &[usize]); 3] = [
    ("F-d data", &[0]),
    ("Env curve", &[1, 2]),
    ("Bil curve", &[3, 4]),
];
const CURVE_HEADER: [&str; 2] = ["drift [%]", "horizontal_force [kN]"];
const N_ID: usize = 0;
const REFERENCE: usize = 1;
const SPECIMEN: usize = 4;
const NEW_REFERENCE: &str = "new reference: complete its citation";
const HEADER_DIFFERS: &str =
    "header differs from the database's: use the template from the Submit page";
/// `csv.field_size_limit()` of Python.
const FIELD_LIMIT: usize = 131_072;

// ---- Python's str, float and csv ----

/// `str.isspace` for one character.
fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `str.strip()`.
fn strip(s: &str) -> &str {
    s.trim_matches(is_py_space)
}

/// The zero of each run of ten decimal digits (category Nd) of Unicode 15.0,
/// the version of Python 3.12.
const DECIMAL_ZEROS: [u32; 68] = [
    0x30, 0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66,
    0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946, 0x19d0, 0x1a80, 0x1a90,
    0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    0x104a0, 0x10d30, 0x11066, 0x110f0, 0x11136, 0x111d0, 0x112f0, 0x11450, 0x114d0, 0x11650,
    0x116c0, 0x11730, 0x118e0, 0x11950, 0x11c50, 0x11d50, 0x11da0, 0x11f50, 0x16a60, 0x16ac0,
    0x16b50, 0x1d7ce, 0x1d7d8, 0x1d7e2, 0x1d7ec, 0x1d7f6, 0x1e140, 0x1e2f0, 0x1e4f0, 0x1e950,
    0x1fbf0,
];

/// True when Python's `float(v)` does not raise. It takes white space around
/// the number, `_` between two digits, inf, nan, and the decimal digits of
/// any script.
fn is_float(v: &str) -> bool {
    let mut ascii = String::with_capacity(v.len());
    for c in v.chars() {
        let n = c as u32;
        if n < 127 {
            ascii.push(c);
        } else if is_py_space(c) {
            ascii.push(' ');
        } else if let Some(z) = DECIMAL_ZEROS.iter().find(|&&z| (z..z + 10).contains(&n)) {
            ascii.push((b'0' + (n - z) as u8) as char);
        } else {
            return false;
        }
    }
    let s = ascii.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']);
    let b = s.as_bytes();
    let between_digits = |i: usize| {
        i > 0 && b[i - 1].is_ascii_digit() && b.get(i + 1).is_some_and(u8::is_ascii_digit)
    };
    if (0..b.len()).any(|i| b[i] == b'_' && !between_digits(i)) {
        return false;
    }
    let s = s.replace('_', "").to_ascii_lowercase();
    let s = s.strip_prefix(['+', '-']).unwrap_or(&s);
    if ["inf", "infinity", "nan"].contains(&s) {
        return true;
    }
    let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
    let whole = digits(s);
    let mut rest = &s[whole..];
    let mut fraction = 0;
    if let Some(r) = rest.strip_prefix('.') {
        fraction = digits(r);
        rest = &r[fraction..];
    }
    if whole + fraction == 0 {
        return false;
    }
    match rest.strip_prefix('e') {
        None => rest.is_empty(),
        Some(e) => {
            let e = e.strip_prefix(['+', '-']).unwrap_or(e);
            !e.is_empty() && digits(e) == e.len()
        }
    }
}

/// `list(csv.reader(io.StringIO(text)))`: the "excel" dialect, lines split at
/// `\n` only. A blank line gives an empty row. `Err` where Python raises.
fn parse(text: &str) -> Result<Vec<Vec<String>>, String> {
    Ok(parse_capped(text, usize::MAX)?.expect("no cap"))
}

/// `parse`, or None when the text has more than `max_cells` cells. A row
/// without a cell counts as one cell.
fn parse_capped(text: &str, max_cells: usize) -> Result<Option<Vec<Vec<String>>>, String> {
    #[derive(PartialEq)]
    enum State {
        StartRecord,
        StartField,
        InField,
        InQuoted,
        QuoteInQuoted,
        EatNewline,
    }
    use State::*;
    let mut rows = Vec::new();
    let mut fields: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut len = 0;
    let mut cells = 0usize;
    let mut state = StartRecord;
    for line in text.split_inclusive('\n') {
        // None is the end of the line.
        for c in line.chars().map(Some).chain([None]) {
            let newline = matches!(c, Some('\n' | '\r'));
            let after_newline =
                |c: Option<char>| if c.is_none() { StartRecord } else { EatNewline };
            let mut add = None;
            let mut save = false;
            state = match (state, c) {
                (StartRecord, None) => StartRecord,
                (StartRecord, _) if newline => EatNewline,
                (StartRecord | StartField, Some('"')) => InQuoted,
                (StartRecord | StartField | InField | QuoteInQuoted, Some(',')) => {
                    save = true;
                    StartField
                }
                (QuoteInQuoted, Some('"')) => {
                    add = c;
                    InQuoted
                }
                (StartRecord | StartField | InField | QuoteInQuoted, _)
                    if c.is_none() || newline =>
                {
                    save = true;
                    after_newline(c)
                }
                (StartRecord | StartField | InField | QuoteInQuoted, _) => {
                    add = c;
                    InField
                }
                (InQuoted, None) => InQuoted,
                (InQuoted, Some('"')) => QuoteInQuoted,
                (InQuoted, _) => {
                    add = c;
                    InQuoted
                }
                (EatNewline, None) => StartRecord,
                (EatNewline, _) if newline => EatNewline,
                (EatNewline, _) => {
                    return Err("CSV: new-line character seen in unquoted field".into());
                }
            };
            if let Some(c) = add {
                if len >= FIELD_LIMIT {
                    return Err(format!(
                        "CSV: field larger than field limit ({FIELD_LIMIT})"
                    ));
                }
                field.push(c);
                len += 1;
            }
            if save {
                fields.push(std::mem::take(&mut field));
                len = 0;
                // The cells of the open row count too.
                if cells + fields.len() > max_cells {
                    return Ok(None);
                }
            }
        }
        if state == StartRecord {
            cells += fields.len().max(1);
            rows.push(std::mem::take(&mut fields));
        }
        if cells > max_cells {
            return Ok(None);
        }
    }
    // The text ends inside a quoted field: Python closes the field.
    if state == InQuoted {
        fields.push(field);
        rows.push(fields);
    }
    Ok(Some(rows))
}

/// The rows of a CSV of the submission. A CSV over `MAX_CSV_CELLS` gets an
/// issue, and None tells the caller to skip its checks.
fn submitted_rows(
    text: &str,
    path: &str,
    issues: &mut Issues,
) -> Result<Option<Vec<Vec<String>>>, String> {
    let rows = parse_capped(text, MAX_CSV_CELLS)?;
    if rows.is_none() {
        let message = format!("CSV too large: more than {MAX_CSV_CELLS} cells");
        issues.push(issue(message, path));
    }
    Ok(rows)
}

/// `data.decode("utf-8-sig")`, or None when the bytes are not UTF-8.
fn decode(data: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(data).ok()?;
    Some(text.strip_prefix('\u{feff}').unwrap_or(text))
}

/// Same as `nullable` in convert-data.ts: '' and 'NaN' are empty.
fn filled(v: &str) -> bool {
    !["", "NaN"].contains(&strip(v))
}

fn blank(row: &[String]) -> bool {
    row.iter().all(|c| strip(c).is_empty())
}

/// A column name that ends with a unit: the regex `\[[^\]]*\]$`.
fn has_unit(name: &str) -> bool {
    name.strip_suffix(']')
        .is_some_and(|s| s.rfind('[').is_some_and(|i| !s[i..].contains(']')))
}

fn curve_path(folder: usize, specimen: &str, suffix: &str) -> String {
    let (dir, stem, _) = CURVE_FOLDERS[folder];
    let tail = if suffix.is_empty() {
        String::new()
    } else {
        format!("_{suffix}")
    };
    format!("{dir}/{stem}_{specimen}{tail}.csv")
}

fn top(path: &str) -> &str {
    path.split('/').next().unwrap_or("")
}

fn issue(message: impl Into<String>, file: &str) -> Issue {
    Issue {
        message: message.into(),
        file: Some(file.into()),
        row: None,
        column: None,
        value: None,
        severity: "error",
    }
}

/// The issues of a check. A file keeps its first `MAX_ISSUES_PER_FILE`
/// issues, then gets one issue that tells so. The check keeps `MAX_ISSUES`
/// issues, then one issue without a file that tells so. The next ones are
/// dropped.
#[derive(Default)]
struct Issues {
    list: Vec<Issue>,
    /// File -> the issues that the checks gave for it.
    counts: HashMap<String, usize>,
    /// True when the check keeps no more issues.
    done: bool,
}

impl Issues {
    fn push(&mut self, new: Issue) {
        if self.done {
            return;
        }
        if self.list.len() >= MAX_ISSUES {
            self.done = true;
            let message = format!(
                "more than {MAX_ISSUES} issues in this submission: the others are not shown"
            );
            self.list.push(Issue {
                file: None,
                ..issue(message, "")
            });
            return;
        }
        let file = new.file.as_deref().unwrap_or_default();
        if !self.counts.contains_key(file) {
            self.counts.insert(file.to_string(), 0);
        }
        let count = self.counts.get_mut(file).expect("inserted");
        *count = count.saturating_add(1);
        if *count <= MAX_ISSUES_PER_FILE {
            self.list.push(new);
        } else if *count == MAX_ISSUES_PER_FILE + 1 {
            let message = format!(
                "more than {MAX_ISSUES_PER_FILE} issues in this file: the others are not shown"
            );
            self.list.push(issue(message, file));
        }
    }

    /// True when the file keeps no more issues: its checks can stop.
    fn full(&self, file: &str) -> bool {
        let full = |&n: &usize| n > MAX_ISSUES_PER_FILE;
        self.done || self.counts.get(file).is_some_and(full)
    }
}

// ---- The reference dataset ----

/// What the reference dataset tells about each column.
struct Dataset {
    header: Vec<Vec<String>>,
    ref_header: Option<Vec<String>>,
    /// Row-4 names; the second occurrence of a name has the tag " [VII]".
    names: Vec<String>,
    width: usize,
    numeric: Vec<usize>,
    known: Vec<HashSet<String>>,
    /// Numeric columns that hold text in the dataset ("x(RILEM)/y (ASTM)"):
    /// a new non-number there is a warning, not an error.
    textual: HashSet<usize>,
    required: Vec<usize>,
    cracks: usize,
    categorical: Vec<usize>,
    ids: HashMap<(String, String), String>,
    references: HashSet<String>,
    flags: [usize; 3],
}

impl Dataset {
    fn new(dataset_csv: &[u8], references_csv: Option<&[u8]>) -> Result<Dataset, String> {
        let text = decode(dataset_csv).ok_or("the reference dataset is not UTF-8")?;
        let rows = parse(text)?;
        if rows.len() < 4 {
            return Err("the reference dataset has less than 4 header rows".into());
        }
        let ref_text = match references_csv {
            Some(data) => Some(decode(data).ok_or("the reference References CSV is not UTF-8")?),
            None => None,
        };
        // Python tests the bytes for truth: an empty file gives no header.
        let ref_header = match ref_text {
            Some(text) if !references_csv.unwrap_or_default().is_empty() => Some(
                parse(text)?
                    .into_iter()
                    .next()
                    .ok_or("the reference References CSV has no row")?,
            ),
            _ => None,
        };
        let plain: Vec<&str> = rows[3].iter().map(|c| strip(c)).collect();
        let width = plain.len();
        let names = (0..width)
            .map(|i| match plain[..i].contains(&plain[i]) {
                true => format!("{} [VII]", plain[i]),
                false => plain[i].to_string(),
            })
            .collect();
        // Rows with a Reference or more: a row with only N_id is a placeholder.
        let data: Vec<Vec<String>> = rows[4..]
            .iter()
            .filter(|r| r.len() > REFERENCE && !blank(&r[REFERENCE..]))
            .map(|r| {
                let mut r = r.clone();
                r.resize(r.len().max(width), String::new());
                r
            })
            .collect();
        let col = |j: usize| data.iter().map(move |r| strip(&r[j]));
        let numeric: Vec<usize> = (0..width).filter(|&j| has_unit(plain[j])).collect();
        let textual = numeric
            .iter()
            .copied()
            .filter(|&j| col(j).any(|v| !["", "NaN"].contains(&v) && !is_float(v)))
            .collect();
        let position = |name: &str| {
            plain
                .iter()
                .position(|n| *n == name)
                .ok_or(format!("the reference dataset has no column {name:?}"))
        };
        let cracks = position("Crack measurements")?;
        let categorical = (SPECIMEN + 1..width)
            .filter(|j| !numeric.contains(j) && *j != cracks)
            .filter(|&j| {
                let values: HashSet<&str> = col(j).filter(|v| !v.is_empty()).collect();
                !values.is_empty() && values.len() <= 15
            })
            .collect();
        let cell = |r: &[String], j: usize| strip(r.get(j).map_or("", |c| c)).to_string();
        let mut references: HashSet<String> = data.iter().map(|r| cell(r, REFERENCE)).collect();
        if let Some(text) = ref_text {
            references.extend(reference_ids(text)?);
        }
        Ok(Dataset {
            ref_header,
            width,
            numeric,
            textual,
            // Reference may stay empty: the curator fills it.
            required: (REFERENCE + 1..width)
                .filter(|&j| col(j).all(filled))
                .collect(),
            cracks,
            categorical,
            known: (0..width)
                .map(|j| col(j).map(str::to_string).collect())
                .collect(),
            ids: data
                .iter()
                .map(|r| ((cell(r, REFERENCE), cell(r, SPECIMEN)), cell(r, N_ID)))
                .collect(),
            references,
            flags: [
                position(FLAGS[0].0)?,
                position(FLAGS[1].0)?,
                position(FLAGS[2].0)?,
            ],
            names,
            header: rows[..4].to_vec(),
        })
    }
}

/// The "Reference ID" column of the References CSV, as `csv.DictReader`
/// reads it: the header is the first row, and a row without cells is skipped.
fn reference_ids(text: &str) -> Result<HashSet<String>, String> {
    let rows = parse(text)?;
    let mut ids = HashSet::new();
    let Some((head, rows)) = rows.split_first() else {
        return Ok(ids);
    };
    for r in rows.iter().filter(|r| !r.is_empty()) {
        let cell = head
            .iter()
            .rposition(|n| n == "Reference ID")
            .and_then(|j| r.get(j))
            .ok_or("the reference References CSV has a row without a Reference ID cell")?;
        ids.insert(strip(cell).to_string());
    }
    ids.remove("");
    Ok(ids)
}

// ---- The checks ----

/// The submitted files: relative path -> local file.
type Files<'a> = BTreeMap<&'a str, &'a Path>;

/// The bytes of a submitted CSV. A CSV over `MAX_CSV_BYTES` is not read: it
/// gets an issue, and None tells the caller to skip its checks.
fn read(files: &Files, path: &str, issues: &mut Issues) -> Result<Option<Vec<u8>>, String> {
    let failed = |e: std::io::Error| format!("could not read {path}: {e}");
    let file = std::fs::File::open(files[path]).map_err(failed)?;
    let size = file.metadata().map_err(failed)?.len();
    if size > MAX_CSV_BYTES {
        let (mib, max) = (size.div_ceil(1 << 20), MAX_CSV_BYTES >> 20);
        issues.push(issue(
            format!("CSV too large: {mib} MiB (max {max} MiB)"),
            path,
        ));
        return Ok(None);
    }
    let mut data = Vec::with_capacity(size as usize);
    file.take(MAX_CSV_BYTES)
        .read_to_end(&mut data)
        .map_err(failed)?;
    Ok(Some(data))
}

/// The submitted specimens, in the order of their rows.
#[derive(Default)]
struct Specimens {
    rows: Vec<(String, Vec<String>)>,
    index: HashMap<String, usize>,
}

/// Every problem in a submission; an empty list means it is clean. The issues
/// and their order are those of the Python `check_submission`.
///
/// `bundle` is the accepted upload (`upload::Bundle`): relative path -> local
/// file. Each file is read when its check needs it: a CSV up to
/// `MAX_CSV_BYTES`, and of a photo the header only. `references_csv` (01_references of the dataset) adds its
/// references to the known ones.
///
/// `Err` holds a message for the log, where the Python check raises an
/// exception: a file that cannot be read, a CSV that Python's reader refuses,
/// a reference dataset without its rows or columns.
pub fn check_submission(
    bundle: &[(String, PathBuf)],
    dataset_csv: &[u8],
    references_csv: Option<&[u8]>,
) -> Result<Vec<Issue>, String> {
    let files: Files = bundle
        .iter()
        .map(|(p, local)| (p.as_str(), local.as_path()))
        .collect();
    if !files.contains_key(DATABASE_CSV) {
        return Ok(vec![issue(
            format!("{DATABASE_CSV} is missing"),
            DATABASE_CSV,
        )]);
    }
    let ds = Dataset::new(dataset_csv, references_csv)?;
    let mut issues = Issues::default();
    let mut submitted = HashSet::new();
    if files.contains_key(REFERENCES_CSV)
        && let Some(data) = read(&files, REFERENCES_CSV, &mut issues)?
    {
        submitted = check_references(&data, &ds, &mut issues)?;
    }
    // A Database CSV over the cap is unusable: no specimens.
    let specimens = match read(&files, DATABASE_CSV, &mut issues)? {
        Some(database) => check_database(&database, &ds, &submitted, &mut issues)?,
        None => None,
    };
    if let Some(specimens) = specimens {
        check_files(&files, &specimens, &ds, &mut issues);
        check_photos(&files, &specimens, &ds, &mut issues)?;
    }
    for path in files.keys() {
        // No more issue is kept: the other curves are not read.
        if issues.done {
            break;
        }
        if CURVE_FOLDERS.iter().any(|f| f.0 == top(path))
            && path.ends_with(".csv")
            && let Some(data) = read(&files, path, &mut issues)?
        {
            check_curve(path, &data, &mut issues)?;
        }
    }
    Ok(issues.list)
}

/// The optional References CSV: one row per new reference, Nref blank.
/// Returns its Reference IDs.
fn check_references(
    data: &[u8],
    ds: &Dataset,
    issues: &mut Issues,
) -> Result<HashSet<String>, String> {
    let f = REFERENCES_CSV;
    let mut ids = HashSet::new();
    let Some(text) = decode(data) else {
        issues.push(issue("not UTF-8: save it as CSV UTF-8", f));
        return Ok(ids);
    };
    let Some(rows) = submitted_rows(text, f, issues)? else {
        return Ok(ids);
    };
    let stripped = |r: &[String]| r.iter().map(|c| strip(c).to_string()).collect::<Vec<_>>();
    let head = stripped(rows.first().map_or(&[], |r| r));
    let want = ds.ref_header.as_ref().filter(|h| !h.is_empty());
    let column = head.iter().rposition(|n| n == "Reference ID");
    let (Some(column), true) = (column, want.is_none_or(|w| stripped(w) == head)) else {
        issues.push(Issue {
            row: Some(1),
            ..issue(HEADER_DIFFERS, f)
        });
        return Ok(ids);
    };
    for (i, r) in rows.iter().enumerate().skip(1).filter(|(_, r)| !blank(r)) {
        let reference = strip(r.get(column).map_or("", |c| c));
        let message = if reference.is_empty() {
            "Reference ID is required"
        } else if ids.contains(reference) {
            "Reference ID repeated in the file"
        } else if ds.references.contains(reference) {
            "already in the database: leave it out"
        } else {
            ""
        };
        if !message.is_empty() {
            issues.push(Issue {
                row: Some(i as u32 + 1),
                column: Some("Reference ID".into()),
                value: Some(reference.to_string()).filter(|v| !v.is_empty()),
                ..issue(message, f)
            });
        }
        ids.insert(reference.to_string());
    }
    Ok(ids)
}

/// Rules 2-9. Returns the specimens, or None if the file is unusable.
fn check_database(
    data: &[u8],
    ds: &Dataset,
    submitted: &HashSet<String>,
    issues: &mut Issues,
) -> Result<Option<Specimens>, String> {
    let f = DATABASE_CSV;
    let at = |message: String, row: usize, j: usize, value: Option<&str>, severity| Issue {
        row: Some(row as u32),
        column: ds.names.get(j).cloned(),
        value: value.map(str::to_string),
        severity,
        ..issue(message, f)
    };
    let Some(text) = decode(data) else {
        issues.push(issue("not UTF-8: save it as CSV UTF-8", f));
        return Ok(None);
    };
    let Some(rows) = submitted_rows(text, f, issues)? else {
        return Ok(None);
    };
    for (i, wanted) in ds.header.iter().enumerate() {
        for (j, want) in wanted.iter().enumerate() {
            let have = rows.get(i).and_then(|r| r.get(j)).map_or("", |c| c);
            if strip(have) != strip(want) {
                issues.push(at(HEADER_DIFFERS.into(), i + 1, j, Some(have), "error"));
                return Ok(None);
            }
        }
    }
    let mut specimens = Specimens::default();
    let mut any = false;
    for (i, r) in rows.into_iter().enumerate().skip(4) {
        if blank(&r) {
            continue;
        }
        any = true;
        let line = i + 1;
        let mut r = r;
        r.resize(r.len().max(ds.width), String::new());
        let mut err = |message: &str, j: usize, value: Option<&str>, severity| {
            issues.push(at(message.into(), line, j, value, severity))
        };
        if !strip(&r[N_ID]).is_empty() {
            let message = "leave N_id blank: the curator assigns it";
            err(message, N_ID, Some(&r[N_ID]), "error");
        }
        for &j in ds.required.iter().filter(|&&j| !filled(&r[j])) {
            let message = "required: every specimen in the database fills it";
            err(message, j, None, "error");
        }
        for &j in &ds.numeric {
            let v = strip(&r[j]);
            if ["", "NaN"].contains(&v) || is_float(v) || ds.known[j].contains(v) {
                continue;
            }
            if v.matches(',').count() == 1 && is_float(&v.replace(',', ".")) {
                err("use a dot as decimal separator", j, Some(v), "error");
            } else if ds.textual.contains(&j) {
                err("not a number: the curator checks it", j, Some(v), "warning");
            } else {
                let message = "not a number (leave it empty or write NaN)";
                err(message, j, Some(v), "error");
            }
        }
        for &j in &ds.categorical {
            let v = strip(&r[j]);
            if filled(v) && !ds.known[j].contains(v) {
                let mut known: Vec<&str> = ds.known[j].iter().map(|k| k.as_str()).collect();
                known.retain(|k| !k.is_empty());
                known.sort_unstable();
                let message = format!("new value {v} (known: {})", known.join(", "));
                err(&message, j, Some(v), "warning");
            }
        }
        let (reference, name) = (strip(&r[REFERENCE]), strip(&r[SPECIMEN]));
        let repeated = specimens.index.contains_key(name);
        if repeated {
            let message = "specimen name repeated in the submission";
            err(message, SPECIMEN, Some(name), "error");
        }
        if let Some(id) = ds.ids.get(&(reference.to_string(), name.to_string())) {
            let message = format!("already in the database as N_id={id}");
            err(&message, SPECIMEN, None, "error");
        }
        if !reference.is_empty()
            && !ds.references.contains(reference)
            && !submitted.contains(reference)
        {
            let message = format!("{NEW_REFERENCE}, or add its row to {REFERENCES_CSV}");
            err(&message, REFERENCE, Some(reference), "warning");
        }
        if !repeated && !name.is_empty() {
            let name = name.to_string();
            specimens.index.insert(name.clone(), specimens.rows.len());
            specimens.rows.push((name, r));
        }
    }
    if !any {
        issues.push(issue("no specimen rows after the 4 header rows", f));
        return Ok(None);
    }
    Ok(Some(specimens))
}

/// Rule 10: flags <-> curve files, both ways.
fn check_files(files: &Files, specimens: &Specimens, ds: &Dataset, issues: &mut Issues) {
    let yes = |row: &[String], flag: usize| strip(&row[ds.flags[flag]]) == "Yes";
    // path -> (specimen, flag)
    let mut expected: HashMap<String, (usize, usize)> = HashMap::new();
    for (flag, (_, folders)) in FLAGS.iter().enumerate() {
        for (s, (name, _)) in specimens.rows.iter().enumerate() {
            for &d in *folders {
                for x in CURVE_FOLDERS[d].2 {
                    expected.insert(curve_path(d, name, x), (s, flag));
                }
            }
        }
    }
    for (name, row) in &specimens.rows {
        for (flag, (title, folders)) in FLAGS.iter().enumerate() {
            let mut paths = folders
                .iter()
                .flat_map(|&d| CURVE_FOLDERS[d].2.iter().map(move |x| (d, x)))
                .map(|(d, x)| curve_path(d, name, x));
            if !yes(row, flag) || paths.any(|p| files.contains_key(p.as_str())) {
                continue;
            }
            let places: Vec<String> = folders
                .iter()
                .map(|&d| format!("{}/", CURVE_FOLDERS[d].0))
                .collect();
            let place = places.join(" or ");
            issues.push(Issue {
                column: Some(title.to_string()),
                value: Some(name.clone()),
                ..issue(
                    format!("\"{title}\" is Yes but {place} has no file for {name}"),
                    DATABASE_CSV,
                )
            });
        }
    }
    for p in files.keys() {
        if !CURVE_FOLDERS.iter().any(|f| f.0 == top(p)) {
            continue;
        }
        match expected.get(*p) {
            None => issues.push(issue(
                "no submitted specimen or unknown suffix for this file",
                p,
            )),
            Some(&(s, flag)) if !yes(&specimens.rows[s].1, flag) => {
                let title = FLAGS[flag].0;
                issues.push(issue(format!("file present but \"{title}\" is not Yes"), p));
            }
            Some(_) => {}
        }
    }
}

/// (folder, specimen, web width or None) of a photo path such as
/// 07_fig_setup/fig_setup_SW1.jpg or 07_fig_setup/fig_setup_SW1-512.webp, or
/// None when the name does not fit a submitted specimen.
fn photo_name<'a>(
    path: &'a str,
    specimens: &Specimens,
) -> Option<(&'static str, &'a str, Option<&'a str>)> {
    let (folder, name) = path.split_once('/').unwrap_or((path, ""));
    let (folder, stem) = *PHOTO_FOLDERS.iter().find(|f| f.0 == folder)?;
    let (base, ext) = name
        .strip_prefix(stem)?
        .strip_prefix('_')?
        .rsplit_once('.')?;
    if PHOTO_TYPES.contains(&ext.to_lowercase().as_str()) && specimens.index.contains_key(base) {
        return Some((folder, base, None));
    }
    let (head, width) = base.rsplit_once('-').unwrap_or(("", base));
    let web = ext == "webp" && WEB_WIDTHS.contains(&width) && specimens.index.contains_key(head);
    web.then_some((folder, head, Some(width)))
}

/// The size that a Git LFS pointer gives, if `data` is one with a size line.
fn pointer_size(data: &[u8]) -> Result<Option<u64>, String> {
    // Python decodes as ASCII, then `str.splitlines` splits at these bytes.
    let digits = data
        .split(|b| matches!(b, b'\n' | b'\r' | 0x0b | 0x0c | 0x1c | 0x1d | 0x1e))
        .filter_map(|line| line.strip_prefix(b"size "))
        .find(|digits| !digits.is_empty() && digits.iter().all(u8::is_ascii_digit));
    match digits {
        // `int()` of Python raises over 4300 digits.
        Some(d) if d.len() > 4300 => Err("a Git LFS pointer has a size over 4300 digits".into()),
        // A number too large for u64 is larger than any limit.
        Some(d) => Ok(Some(String::from_utf8_lossy(d).parse().unwrap_or(u64::MAX))),
        None => Ok(None),
    }
}

/// Photo names, types and sizes, and the crack photo of a crack method.
fn check_photos(
    files: &Files,
    specimens: &Specimens,
    ds: &Dataset,
    issues: &mut Issues,
) -> Result<(), String> {
    let mut originals: HashMap<(&str, &str), &str> = HashMap::new();
    let mut webs = Vec::new();
    for (&p, &local) in files {
        let Some((_, stem)) = PHOTO_FOLDERS.iter().find(|f| f.0 == top(p)) else {
            continue;
        };
        let Some((folder, s, width)) = photo_name(p, specimens) else {
            issues.push(issue(
                format!(
                    "name it {stem}_<specimen>.jpg (or .png), with the name of a specimen of \
                     the submission"
                ),
                p,
            ));
            continue;
        };
        // The first bytes tell the type. A Git LFS pointer is read whole. Of
        // a JPEG or PNG photo, the header gives the pixel size.
        let failed = |e: std::io::Error| format!("could not read {p}: {e}");
        let mut file = std::fs::File::open(local).map_err(failed)?;
        let mut size = file.metadata().map_err(failed)?.len();
        let mut head = Vec::new();
        (&mut file)
            .take(LFS_POINTER.len() as u64)
            .read_to_end(&mut head)
            .map_err(failed)?;
        // A pointer is under 200 bytes. A longer file with its first line is
        // not a pointer, and is not read whole.
        let pointer = head == LFS_POINTER && size <= MAX_POINTER_BYTES;
        if pointer {
            file.read_to_end(&mut head).map_err(failed)?;
            size = pointer_size(&head)?.unwrap_or(head.len() as u64);
        }
        let ext = p.rsplit_once('.').map_or("", |x| x.1).to_lowercase();
        if size > MAX_PHOTO_BYTES {
            let mb = MAX_PHOTO_BYTES >> 20;
            issues.push(issue(format!("photo larger than {mb} MB"), p));
        }
        let magic: &[u8] = match ext.as_str() {
            "jpg" | "jpeg" => b"\xff\xd8\xff",
            "png" => b"\x89PNG\r\n\x1a\n",
            _ => b"RIFF",
        };
        let not_image = || issue(format!("not a {} image", ext.to_uppercase()), p);
        if pointer {
            // The photo is on the LFS server: no header here.
        } else if !head.starts_with(magic) {
            issues.push(not_image());
        } else if width.is_none() && size <= MAX_PHOTO_BYTES {
            // A file over MAX_PHOTO_BYTES has its issue: no scan of it.
            match photos::header_size(&mut BufReader::new(&file)).map_err(failed)? {
                None => issues.push(not_image()),
                Some(header) => {
                    if let Err(message) = header.check() {
                        issues.push(issue(message, p));
                    }
                }
            }
        }
        if width.is_some() {
            webs.push((folder, s, p));
        } else if let Entry::Vacant(free) = originals.entry((folder, s)) {
            free.insert(p);
        } else {
            issues.push(issue("one photo per specimen in each folder", p));
        }
    }
    for (folder, s, p) in webs {
        if !originals.contains_key(&(folder, s)) {
            issues.push(issue("web version without its photo", p));
        }
    }
    for (s, r) in &specimens.rows {
        let v = strip(&r[ds.cracks]);
        let method = filled(v) && v != "No";
        match originals.get(&("10_fig_cracks", s.as_str())) {
            None if method => issues.push(Issue {
                column: Some(ds.names[ds.cracks].clone()),
                value: Some(v.to_string()),
                severity: "warning",
                ..issue(
                    format!(
                        "add the crack photo 10_fig_cracks/fig_cracks_{s}.jpg, or leave this \
                         column empty"
                    ),
                    DATABASE_CSV,
                )
            }),
            Some(photo) if !method => issues.push(issue(
                format!("crack photo present but \"Crack measurements\" of {s} names no method"),
                photo,
            )),
            _ => {}
        }
    }
    Ok(())
}

/// Rule 11: header, at least 2 rows, 2 floats per row.
fn check_curve(path: &str, data: &[u8], issues: &mut Issues) -> Result<(), String> {
    let Some(text) = decode(data) else {
        issues.push(issue("not UTF-8", path));
        return Ok(());
    };
    let Some(rows) = submitted_rows(text, path, issues)? else {
        return Ok(());
    };
    let filled: Vec<&Vec<String>> = rows.iter().filter(|r| !blank(r)).collect();
    let header = filled.first().map(|r| r.iter().map(|c| strip(c)));
    if !header.is_some_and(|h| h.eq(CURVE_HEADER)) {
        issues.push(Issue {
            row: Some(1),
            ..issue(format!("header must be {}", CURVE_HEADER.join(",")), path)
        });
        return Ok(());
    }
    if filled.len() < 3 {
        issues.push(issue("needs at least 2 data rows", path));
    }
    // As in Python, the rows after the first one, even when the header comes
    // after a blank line.
    for (i, r) in rows.iter().enumerate().skip(1).filter(|(_, r)| !blank(r)) {
        if issues.full(path) {
            break;
        }
        if r.len() != 2 || !r.iter().all(|c| is_float(c)) {
            issues.push(Issue {
                row: Some(i as u32 + 1),
                value: Some(r.join(",")),
                ..issue("expected 2 numbers", path)
            });
        }
    }
    Ok(())
}

// ---- The command line ----

/// Every file under `folder`: relative path with `/` -> local file.
fn read_folder(
    folder: &Path,
    prefix: &str,
    out: &mut Vec<(String, PathBuf)>,
) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let relative = format!("{prefix}{name}");
        if path.is_dir() {
            read_folder(&path, &format!("{relative}/"), out)?;
        } else if path.is_file() {
            out.push((relative, path));
        }
    }
    Ok(())
}

/// The issues of the folder, sorted by file, row, column and message.
pub fn check_folder(
    folder: &Path,
    dataset: &Path,
    references: Option<&Path>,
) -> Result<Vec<Issue>, String> {
    let load = |p: &Path| std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()));
    let mut bundle = Vec::new();
    read_folder(folder, "", &mut bundle).map_err(|e| format!("{}: {e}", folder.display()))?;
    let references = references.map(load).transpose()?;
    let mut issues = check_submission(&bundle, &load(dataset)?, references.as_deref())?;
    issues.sort_by_key(|i| {
        let Issue {
            message,
            file,
            row,
            column,
            value,
            severity,
        } = i.clone();
        (file, row, column, message, value, severity)
    });
    Ok(issues)
}

/// `eesd-import validate FOLDER DATASET.csv [REFERENCES.csv]`: prints the
/// sorted issues as a JSON list. Exit code 0 without an error issue, 1 with
/// one, 2 when the check cannot run.
pub fn cli(args: &[String]) -> i32 {
    let [folder, dataset, references @ ..] = args else {
        eprintln!("usage: eesd-import validate FOLDER DATASET.csv [REFERENCES.csv]");
        return 2;
    };
    let references = references.first().map(Path::new);
    match check_folder(Path::new(folder), Path::new(dataset), references) {
        Ok(issues) => {
            println!("{}", serde_json::to_string_pretty(&issues).unwrap());
            issues.iter().any(|i| i.severity == "error") as i32
        }
        Err(e) => {
            eprintln!("validate: {e}");
            2
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
