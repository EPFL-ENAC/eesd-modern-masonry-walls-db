//! The cases of `tools/tests/test_validate.py` (tools-0.4.1), with the same
//! names, and the Python results of `tests/data/python_vectors.json` for the
//! CSV reader, `float()` and `str.strip()`.

use super::*;
use std::sync::LazyLock;

pub(crate) const NAME: &str = "SW0.1-new";
/// The start of a JPEG of 2 x 1 pixels: SOI, an APP0 segment, the SOF0 header.
const JPEG: &[u8] = b"\xff\xd8\xff\xe0\0\x08a jpeg\xff\xc0\0\x0b\x08\0\x01\0\x02\x01\x01\x11\0";
const WEBP: &[u8] = b"RIFF\x00\x00\x00\x00WEBPVP8 ";
/// The start of an RGB PNG of 2 x 1 pixels, 8 bits: the signature, the IHDR
/// chunk, and the first bytes of the IDAT chunk.
const PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x02\0\0\0\x01\x08\x02\0\0\0-crc\0\0\0\x03IDAT...";

pub(crate) type Kit = BTreeMap<String, Vec<u8>>;

pub(crate) fn data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")
}

static DATASET: LazyLock<Vec<u8>> =
    LazyLock::new(|| std::fs::read(data().join(DATABASE_CSV)).unwrap());
static REFERENCES: LazyLock<Vec<u8>> =
    LazyLock::new(|| std::fs::read(data().join(REFERENCES_CSV)).unwrap());
static HEADER: LazyLock<Vec<Vec<String>>> = LazyLock::new(|| rows(&DATASET)[..4].to_vec());
static REF_HEADER: LazyLock<Vec<String>> = LazyLock::new(|| rows(&REFERENCES)[0].clone());

fn rows(data: &[u8]) -> Vec<Vec<String>> {
    parse(decode(data).unwrap()).unwrap()
}

/// `csv.writer` with CRLF, after a BOM.
fn csv(rows: &[Vec<String>]) -> Vec<u8> {
    let mut out = String::from("\u{feff}");
    for r in rows {
        let cells: Vec<String> = r
            .iter()
            .map(|c| match c.contains([',', '"', '\r', '\n']) {
                true => format!("\"{}\"", c.replace('"', "\"\"")),
                false => c.clone(),
            })
            .collect();
        out += &cells.join(",");
        out += "\r\n";
    }
    out.into_bytes()
}

/// As `COL` in Python: the last column with this name.
pub(crate) fn col(name: &str) -> usize {
    HEADER[3].iter().rposition(|n| strip(n) == name).unwrap()
}

pub(crate) fn example() -> Vec<String> {
    let all = rows(&DATASET);
    let mut row = all[4..].iter().find(|r| r[N_ID] == "227").unwrap().clone();
    row[N_ID] = String::new();
    row[SPECIMEN] = NAME.into();
    // SW0.1 has a crack method, which needs a crack photo: the kit has none.
    row[col("Crack measurements")] = String::new();
    row
}

pub(crate) fn kit(rows: &[Vec<String>]) -> Kit {
    let mut all = HEADER.clone();
    all.extend(rows.iter().cloned());
    let mut bundle = Kit::from([
        (DATABASE_CSV.to_string(), csv(&all)),
        ("README.txt".to_string(), b"note".to_vec()),
    ]);
    for (folder, _, _) in CURVE_FOLDERS {
        for entry in std::fs::read_dir(data().join(folder)).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            let name = name.replace("0227", NAME);
            bundle.insert(format!("{folder}/{name}"), std::fs::read(&path).unwrap());
        }
    }
    bundle
}

pub(crate) fn starter() -> Kit {
    kit(&[example()])
}

fn with(column: &str, value: &str) -> Kit {
    let mut row = example();
    row[col(column)] = value.into();
    kit(&[row])
}

/// Write the bundle to a folder and check it.
fn check_refs(bundle: &Kit, references: Option<&[u8]>) -> Vec<Issue> {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<(String, PathBuf)> = bundle
        .iter()
        .enumerate()
        .map(|(n, (path, data))| {
            let local = dir.path().join(format!("file-{n}"));
            std::fs::write(&local, data).unwrap();
            (path.clone(), local)
        })
        .collect();
    check_submission(&files, &DATASET, references).unwrap()
}

fn check(bundle: &Kit) -> Vec<Issue> {
    check_refs(bundle, None)
}

fn msgs_of(bundle: &Kit, severity: &str) -> Vec<String> {
    let issues = check(bundle).into_iter();
    issues
        .filter(|i| i.severity == severity)
        .map(|i| i.message)
        .collect()
}

fn msgs(bundle: &Kit) -> Vec<String> {
    msgs_of(bundle, "error")
}

fn clean(issues: Vec<Issue>) {
    assert!(issues.is_empty(), "{issues:?}");
}

fn new_ref_warning() -> String {
    format!("new reference: complete its citation, or add its row to {REFERENCES_CSV}")
}

// ---- Python's csv, float and strip ----

static VECTORS: LazyLock<serde_json::Value> = LazyLock::new(|| {
    serde_json::from_slice(&std::fs::read(data().join("python_vectors.json")).unwrap()).unwrap()
});

#[test]
fn csv_reader_like_python() {
    for case in VECTORS["csv"].as_array().unwrap() {
        let text = case[0].as_str().unwrap();
        let want: Option<Vec<Vec<String>>> = serde_json::from_value(case[1].clone()).unwrap();
        assert_eq!(parse(text).ok(), want, "{text:?}");
    }
    assert!(parse(&"x".repeat(FIELD_LIMIT)).is_ok());
    assert!(parse(&"x".repeat(FIELD_LIMIT + 1)).is_err());
}

#[test]
fn float_like_python() {
    for case in VECTORS["float"].as_array().unwrap() {
        let text = case[0].as_str().unwrap();
        assert_eq!(is_float(text), case[1].as_bool().unwrap(), "{text:?}");
    }
}

#[test]
fn strip_like_python() {
    for case in VECTORS["strip"].as_array().unwrap() {
        let text = case[0].as_str().unwrap();
        assert_eq!(strip(text), case[1].as_str().unwrap(), "{text:?}");
    }
    let spaces: HashSet<u32> = serde_json::from_value(VECTORS["ws"].clone()).unwrap();
    for c in (0..=0x10ffff).filter_map(char::from_u32) {
        assert_eq!(is_py_space(c), spaces.contains(&(c as u32)), "{c:?}");
    }
    let zeros: Vec<u32> = serde_json::from_value(VECTORS["zeros"].clone()).unwrap();
    assert_eq!(zeros, DECIMAL_ZEROS);
}

#[test]
fn unit_regex() {
    assert!(has_unit("H [m]") && has_unit("a] [b]") && has_unit("[]"));
    assert!(!has_unit("H") && !has_unit("H [m] x") && !has_unit("a]") && !has_unit("[a]]"));
}

// ---- test_validate.py ----

#[test]
fn starter_kit_is_clean() {
    clean(check(&starter()));
}

#[test]
fn rule1_missing_database() {
    let b = Kit::from([("README.txt".to_string(), b"x".to_vec())]);
    assert_eq!(msgs(&b), [format!("{DATABASE_CSV} is missing")]);
}

#[test]
fn non_utf8() {
    let mut b = starter();
    b.insert(DATABASE_CSV.into(), vec![0xe9]);
    assert!(msgs(&b).iter().any(|m| m.contains("UTF-8")));
}

#[test]
fn rule2_header_mismatch_stops() {
    let mut head = HEADER.clone();
    head[3][col("H [m]")] = "H [cm]".into();
    head.push(example());
    let mut b = starter();
    b.insert(DATABASE_CSV.into(), csv(&head));
    let issues: Vec<Issue> = check(&b)
        .into_iter()
        .filter(|i| i.file.as_deref() == Some(DATABASE_CSV))
        .collect();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].row, Some(4));
    assert_eq!(issues[0].column.as_deref(), Some("H [m]"));
    assert_eq!(issues[0].value.as_deref(), Some("H [cm]"));
    assert!(issues[0].message.contains("template from the Submit page"));
}

#[test]
fn rule3_no_data_rows() {
    let mut b = starter();
    let mut all = HEADER.clone();
    all.push(vec![String::new(); HEADER[3].len()]);
    b.insert(DATABASE_CSV.into(), csv(&all));
    assert!(msgs(&b)[0].contains("no specimen rows"));
}

#[test]
fn rule3_no_limit_on_the_number_of_specimens() {
    let mut ex = example();
    for flag in ["F-d data", "Env curve", "Bil curve"] {
        ex[col(flag)] = "No".into();
    }
    let mut all = HEADER.clone();
    for i in 0..30 {
        let mut row = ex.clone();
        row[SPECIMEN] = format!("{NAME}-{i}");
        all.push(row);
    }
    let b = Kit::from([(DATABASE_CSV.to_string(), csv(&all))]);
    assert_eq!(msgs(&b), [""; 0]);
}

#[test]
fn rule4_n_id_filled() {
    let issues = check(&with("N_id", "300"));
    assert!(issues[0].message.contains("leave N_id blank"));
    assert_eq!(issues[0].value.as_deref(), Some("300"));
}

#[test]
fn no_n_column() {
    assert_eq!(HEADER[3][N_ID], "N_id");
    assert!(!HEADER[3].iter().any(|n| strip(n) == "N"));
}

#[test]
fn rule5_required() {
    for column in ["Specimen name", "Unit type", "H [m]"] {
        let issues = check(&with(column, ""));
        let hit =
            |i: &Issue| i.message.starts_with("required") && i.column.as_deref() == Some(column);
        assert!(issues.iter().any(hit), "{column}");
    }
}

#[test]
fn rule5_required_is_computed() {
    let ds = Dataset::new(&DATASET, None).unwrap();
    let required: Vec<&str> = ds.required.iter().map(|&j| ds.names[j].as_str()).collect();
    assert!(required.contains(&"Specimen name") && required.contains(&"Unit type"));
    assert!(!required.contains(&"Reference")); // the curator may fill it
}

#[test]
fn rule5_reference_may_be_empty() {
    clean(check_refs(&with("Reference", ""), Some(&REFERENCES)));
}

#[test]
fn rule6_comma_decimal() {
    let issues = check(&with("H [m]", "1,4"));
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].row, Some(5));
    assert_eq!(issues[0].column.as_deref(), Some("H [m]"));
    assert!(issues[0].message.contains("dot as decimal separator"));
}

#[test]
fn rule6_not_a_number() {
    assert!(msgs(&with("L [m]", "abc"))[0].contains("not a number"));
}

#[test]
fn rule6_new_text_in_a_textual_column_warns() {
    let issues = check(&with("Gm [MPa]", "900(RILEM)"));
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].severity, "warning");
    assert_eq!(issues[0].column.as_deref(), Some("Gm [MPa]"));
}

#[test]
fn rule6_dataset_rows_pass() {
    let ds = Dataset::new(&DATASET, None).unwrap();
    let mut all = HEADER.clone();
    let filled = |r: &&Vec<String>| !blank(&r[N_ID + 1..]);
    all.extend(rows(&DATASET)[4..].iter().filter(filled).cloned());
    let b = Kit::from([(DATABASE_CSV.to_string(), csv(&all))]);
    let numeric: HashSet<&str> = ds.numeric.iter().map(|&j| ds.names[j].as_str()).collect();
    let bad = |i: &Issue| i.column.as_deref().is_some_and(|c| numeric.contains(c));
    assert!(!check(&b).iter().any(bad));
    // Only these columns hold non-floats in the dataset.
    let mut mixed: Vec<&str> = ds.textual.iter().map(|&j| ds.names[j].as_str()).collect();
    mixed.sort();
    assert_eq!(mixed, ["Gm [MPa]", "fm,t [MPa]"]);
}

#[test]
fn rule7_new_value_warns() {
    let w = msgs_of(&with("Unit type", "XYZ"), "warning");
    assert!(w[0].starts_with("new value XYZ (known: AAC"), "{w:?}");
}

#[test]
fn rule8_duplicate_in_submission() {
    let b = kit(&[example(), example()]);
    assert!(msgs(&b).iter().any(|m| m.contains("repeated")));
}

#[test]
fn rule8_already_in_dataset() {
    let m = msgs(&with("Specimen name", "SW0.1"));
    assert!(
        m.contains(&"already in the database as N_id=227".to_string()),
        "{m:?}"
    );
}

#[test]
fn rule9_new_reference_warns() {
    let w = msgs_of(&with("Reference", "Doe et al. (2027)"), "warning");
    assert_eq!(w, [new_ref_warning()]);
}

/// Inzunza Araya et al. (2027c) is in 01_references, with no specimen yet.
#[test]
fn rule9_reference_of_01_references_is_known() {
    let b = with("Reference", "Inzunza Araya et al. (2027c)");
    let messages: Vec<String> = check(&b).into_iter().map(|i| i.message).collect();
    assert_eq!(messages, [new_ref_warning()]);
    clean(check_refs(&b, Some(&REFERENCES)));
}

fn refs(rows: &[Vec<String>]) -> Vec<u8> {
    let mut all = vec![REF_HEADER.clone()];
    all.extend(rows.iter().cloned());
    csv(&all)
}

fn reference(id: &str, nref: &str) -> Vec<String> {
    let at = |name: &str| REF_HEADER.iter().position(|n| n == name).unwrap();
    let mut row = vec![String::new(); REF_HEADER.len()];
    row[at("Nref")] = nref.into();
    row[at("Reference ID")] = id.into();
    row[at("Reference")] = "Doe J. (2027). A wall test.".into();
    row
}

/// (severity, file, row, message) of each issue.
fn ref_issues(file: Vec<u8>) -> Vec<(&'static str, String, Option<u32>, String)> {
    let mut b = with("Reference", "Doe et al. (2027)");
    b.insert(REFERENCES_CSV.into(), file);
    check_refs(&b, Some(&REFERENCES))
        .into_iter()
        .map(|i| (i.severity, i.file.unwrap(), i.row, i.message))
        .collect()
}

#[test]
fn references_file_is_optional_and_may_be_empty() {
    clean(check_refs(&starter(), Some(&REFERENCES)));
    let mut b = starter();
    b.insert(REFERENCES_CSV.into(), refs(&[]));
    clean(check_refs(&b, Some(&REFERENCES)));
}

#[test]
fn submitted_reference_is_known_and_nref_may_be_blank() {
    assert_eq!(ref_issues(refs(&[reference("Doe et al. (2027)", "")])), []);
    assert_eq!(
        ref_issues(refs(&[reference("Doe et al. (2027)", "99")])),
        []
    );
}

#[test]
fn references_header_must_match() {
    let s = |cells: &[&str]| cells.iter().map(|c| c.to_string()).collect::<Vec<_>>();
    let bad = csv(&[
        s(&["Nref", "Reference ID", "Citation"]),
        s(&["", "Doe et al. (2027)", "x"]),
    ]);
    let got = ref_issues(bad);
    assert_eq!(got.len(), 2);
    assert_eq!(
        (got[0].0, got[0].1.as_str(), got[0].2),
        ("error", REFERENCES_CSV, Some(1))
    );
    assert!(got[0].3.contains("header differs"));
    // The file is unusable: the Reference is new.
    assert_eq!(got[1].3, new_ref_warning());
}

#[test]
fn reference_id_required_unique_and_new() {
    let got = ref_issues(refs(&[
        reference("Doe et al. (2027)", ""),
        reference("", ""),
        reference("Doe et al. (2027)", ""),
        reference("Inzunza Araya et al. (2027c)", ""),
    ]));
    let e = |row: u32, m: &str| {
        (
            "error",
            REFERENCES_CSV.to_string(),
            Some(row),
            m.to_string(),
        )
    };
    assert_eq!(
        got,
        [
            e(3, "Reference ID is required"),
            e(4, "Reference ID repeated in the file"),
            e(5, "already in the database: leave it out"),
        ]
    );
}

#[test]
fn rule10_flag_without_file() {
    let mut b = starter();
    b.remove(&format!("02_fd_curve/fd_curve_{NAME}.csv"));
    let want = format!("\"F-d data\" is Yes but 02_fd_curve/ has no file for {NAME}");
    assert_eq!(msgs(&b), [want]);
}

#[test]
fn rule10_file_without_flag() {
    let m: HashSet<String> = msgs(&with("Bil curve", "No")).into_iter().collect();
    let want = "file present but \"Bil curve\" is not Yes".to_string();
    assert_eq!(m, HashSet::from([want]));
}

#[test]
fn rule10_unknown_specimen_or_suffix() {
    let mut b = starter();
    let files = [
        "03_envelope_Pavia/envelope_other_neg.csv",
        "04_envelope_EPFL/envelope_SW0.1-new_neg_cycle1.csv",
    ];
    for f in files {
        b.insert(f.into(), b"x".to_vec());
    }
    let issues = check(&b).into_iter();
    let mut errs: Vec<String> = issues
        .filter(|i| i.message.contains("no submitted"))
        .map(|i| i.file.unwrap())
        .collect();
    errs.sort();
    assert_eq!(errs, files);
}

#[test]
fn rule11_curves() {
    let mut b = starter();
    let p = format!("02_fd_curve/fd_curve_{NAME}.csv");
    b.insert(p.clone(), b"drift,force\n0,1\n1,2\n".to_vec());
    let rows: Vec<Option<u32>> = check(&b).iter().map(|i| i.row).collect();
    assert_eq!(rows, [Some(1)]);
    b.insert(
        p.clone(),
        b"drift [%],horizontal_force [kN]\n0,1\n".to_vec(),
    );
    assert_eq!(msgs(&b), ["needs at least 2 data rows"]);
    b.insert(
        p,
        b"drift [%],horizontal_force [kN]\n0,1\n1,x\n2,3\n".to_vec(),
    );
    let issues = check(&b);
    assert_eq!(issues.len(), 1);
    assert_eq!(
        (issues[0].row, issues[0].value.as_deref()),
        (Some(3), Some("1,x"))
    );
}

/// `make_validator` only adds the two loaders: the check with the references.
#[test]
fn make_validator() {
    clean(check(&starter()));
    let b = with("Reference", "Inzunza Araya et al. (2027c)");
    clean(check_refs(&b, Some(&REFERENCES)));
}

#[test]
fn cli_exit_codes() {
    let dir = tempfile::tempdir().unwrap();
    let write = |b: &Kit| {
        for (rel, data) in b {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, data).unwrap();
        }
    };
    let s = |p: PathBuf| p.to_str().unwrap().to_string();
    let folder = s(dir.path().to_path_buf());
    let (dataset, references) = (s(data().join(DATABASE_CSV)), s(data().join(REFERENCES_CSV)));
    let with_refs = [folder.clone(), dataset.clone(), references];
    write(&starter());
    assert_eq!(cli(&with_refs), 0);
    // With the References CSV of the dataset, (2027c) is known.
    write(&with("Reference", "Inzunza Araya et al. (2027c)"));
    assert_eq!(cli(&with_refs), 0);
    let check = |refs| check_folder(dir.path(), Path::new(&dataset), refs);
    let references = data().join(REFERENCES_CSV);
    clean(check(Some(&references)).unwrap());
    std::fs::remove_file(dir.path().join(format!("02_fd_curve/fd_curve_{NAME}.csv"))).unwrap();
    assert_eq!(cli(&[folder, dataset.clone()]), 1);
    let issues = check(None).unwrap();
    assert!(
        issues
            .iter()
            .any(|i| i.message.contains("\"F-d data\" is Yes"))
    );
    assert_eq!(cli(&[]), 2);
}

#[test]
fn crack_method_warns_that_a_photo_is_needed() {
    let issues = check(&with("Crack measurements", "DIC + ACDM v2.0"));
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].severity, "warning");
    assert_eq!(issues[0].column.as_deref(), Some("Crack measurements"));
    assert!(issues[0].message.contains("crack photo"));
    clean(check(&with("Crack measurements", "No")));
}

fn lfs_pointer(size: u64) -> Vec<u8> {
    let oid = "0".repeat(64);
    format!("version https://git-lfs.github.com/spec/v1\noid sha256:{oid}\nsize {size}\n")
        .into_bytes()
}

fn photos(method: &str) -> Kit {
    let mut b = with("Crack measurements", method);
    for kind in ["07_fig_setup/fig_setup", "08_fig_failmode/fig_failmode"] {
        b.insert(format!("{kind}_{NAME}.jpg"), JPEG.to_vec());
    }
    b.insert(format!("09_fig_materials/fig_mat_{NAME}.png"), PNG.to_vec());
    b.insert(
        format!("10_fig_cracks/fig_cracks_{NAME}.JPG"),
        JPEG.to_vec(),
    );
    b
}

#[test]
fn photos_are_accepted_and_the_crack_photo_satisfies_the_method() {
    clean(check(&photos("DIC + ACDM v2.0")));
}

/// In the pull request, each photo is a Git LFS pointer, with its web
/// versions beside it.
#[test]
fn web_versions_and_lfs_pointers_are_accepted() {
    let mut b = photos("DIC + ACDM v2.0");
    for (p, d) in b.iter_mut() {
        if p.contains("fig_") {
            *d = lfs_pointer(1000);
        }
    }
    b.insert(
        format!("07_fig_setup/fig_setup_{NAME}-512.webp"),
        WEBP.to_vec(),
    );
    b.insert(
        format!("07_fig_setup/fig_setup_{NAME}-1920.webp"),
        lfs_pointer(900),
    );
    clean(check(&b));
}

#[test]
fn bad_photo() {
    let big = [JPEG, &vec![0; 21 << 20]].concat();
    let cases: [(String, Vec<u8>, &str); 14] = [
        (
            format!("07_fig_setup/setup_{NAME}.jpg"),
            JPEG.to_vec(),
            "name it fig_setup_<specimen>",
        ),
        (
            "07_fig_setup/fig_setup_other.jpg".into(),
            JPEG.to_vec(),
            "name it fig_setup_<specimen>",
        ),
        (
            format!("07_fig_setup/fig_setup_{NAME}.gif"),
            JPEG.to_vec(),
            "name it fig_setup_<specimen>",
        ),
        (
            format!("07_fig_setup/fig_setup_{NAME}.jpeg"),
            b"text".to_vec(),
            "not a JPEG image",
        ),
        (
            format!("07_fig_setup/fig_setup_{NAME}.jpg"),
            lfs_pointer(21 << 20),
            "20 MB",
        ),
        (format!("07_fig_setup/fig_setup_{NAME}.jpg"), big, "20 MB"),
        // The magic bytes without a header that gives the size.
        (
            format!("07_fig_setup/fig_setup_{NAME}.jpg"),
            b"\xff\xd8\xff\xe0 a jpeg".to_vec(),
            "not a JPG image",
        ),
        (
            format!("07_fig_setup/fig_setup_{NAME}.jpg"),
            b"\xff\xd8\xff\xda\0\x02".to_vec(),
            "not a JPG image",
        ),
        (
            format!("07_fig_setup/fig_setup_{NAME}.jpg"),
            jpeg_header(0, 100),
            "not a JPG image",
        ),
        (
            format!("09_fig_materials/fig_mat_{NAME}.png"),
            b"\x89PNG\r\n\x1a\n...".to_vec(),
            "not a PNG image",
        ),
        // A header that declares more than 50 megapixels.
        (
            format!("07_fig_setup/fig_setup_{NAME}.jpg"),
            jpeg_header(65535, 65535),
            "photo too large: 65535 x 65535 pixels (max 50 megapixels)",
        ),
        (
            format!("09_fig_materials/fig_mat_{NAME}.png"),
            png_header(100_000, 501),
            "photo too large: 100000 x 501 pixels (max 50 megapixels)",
        ),
        (
            format!("07_fig_setup/fig_setup_{NAME}.png"),
            PNG.to_vec(),
            "one photo",
        ),
        (
            format!("09_fig_materials/fig_mat_{NAME}-512.webp"),
            WEBP.to_vec(),
            "without its photo",
        ),
    ];
    for (path, data, message) in cases {
        let mut b = photos("DIC + ACDM v2.0");
        b.remove(&format!("09_fig_materials/fig_mat_{NAME}.png"));
        if !message.contains("one photo") {
            b.remove(&format!("07_fig_setup/fig_setup_{NAME}.jpg"));
        }
        b.insert(path.clone(), data);
        let m = msgs(&b);
        assert!(m.len() == 1 && m[0].contains(message), "{path}: {m:?}");
    }
}

/// The first bytes of a JPEG whose SOF header declares `w` x `h` pixels.
fn jpeg_header(w: u16, h: u16) -> Vec<u8> {
    let mut out = JPEG[..JPEG.len() - 8].to_vec();
    out.extend(h.to_be_bytes());
    out.extend(w.to_be_bytes());
    out.extend(b"\x01\x01\x11\0");
    out
}

/// The first bytes of an RGB PNG of 8 bits whose IHDR chunk declares `w` x
/// `h` pixels.
fn png_header(w: u32, h: u32) -> Vec<u8> {
    png_format(w, h, 8, 2, false)
}

/// The same for a bit depth and a colour type (0 grey, 2 RGB, 3 palette, 4
/// grey with alpha, 6 RGBA), with a tRNS chunk or not.
fn png_format(w: u32, h: u32, depth: u8, colour: u8, trns: bool) -> Vec<u8> {
    let mut out = PNG[..16].to_vec();
    out.extend(w.to_be_bytes());
    out.extend(h.to_be_bytes());
    out.extend([depth, colour]);
    out.extend(b"\0\0\0-crc\0\0\0\x04tEXtnote-crc");
    if trns {
        out.extend(b"\0\0\0\x02tRNS\0\0-crc");
    }
    out.extend(b"\0\0\0\x03IDAT...");
    out
}

/// The decoded pixels of a PNG are 80 MB at most: 20 megapixels of RGBA at 8
/// bits. A grey image of 8 bits reaches the pixel cap first.
#[test]
fn png_decoded_size_limit() {
    let png = format!("09_fig_materials/fig_mat_{NAME}.png");
    let with = |image: Vec<u8>| {
        let mut b = photos("DIC + ACDM v2.0");
        b.insert(png.clone(), image);
        check(&b)
    };
    // (bit depth, colour type, tRNS, bytes per pixel)
    let formats = [
        (8, 0, false, 1),
        (1, 0, true, 2),
        (16, 0, false, 2),
        (8, 4, false, 2),
        (8, 3, false, 3),
        (8, 2, false, 3),
        (4, 3, true, 4),
        (8, 2, true, 4),
        (8, 6, false, 4),
        (16, 4, false, 4),
        (16, 2, false, 6),
        (16, 2, true, 8),
        (16, 6, false, 8),
    ];
    for (depth, colour, trns, bytes) in formats {
        // The largest height that passes for a width of 5000 pixels.
        let h = (photos::MAX_DECODED_BYTES.min(photos::MAX_PHOTO_PIXELS * bytes) / (5000 * bytes))
            as u32;
        clean(with(png_format(5000, h, depth, colour, trns)));
        let issues = with(png_format(5000, h + 1, depth, colour, trns));
        let found: Vec<_> = issues.iter().map(|i| i.message.as_str()).collect();
        let megapixels = (h + 1) as f64 * 5000.0 / 1e6;
        let wanted = match bytes {
            1 => format!(
                "photo too large: 5000 x {} pixels (max 50 megapixels)",
                h + 1
            ),
            _ => format!(
                "PNG too large: {megapixels:.1} megapixels at {bytes} bytes per pixel (max 80 \
                 MB of pixels): send a JPEG or a smaller PNG"
            ),
        };
        assert_eq!(found, [wanted], "{depth} {colour} {trns}");
        assert_eq!(issues[0].file.as_deref(), Some(png.as_str()));
        assert_eq!(issues[0].severity, "error");
    }
    let issues = with(png_format(8177, 4921, 16, 6, false));
    assert_eq!(
        issues[0].message,
        "PNG too large: 40.2 megapixels at 8 bytes per pixel (max 80 MB of pixels): send a \
         JPEG or a smaller PNG"
    );
    // A bit depth that the colour type does not have, and no IDAT chunk.
    for bad in [
        png_format(2, 1, 16, 3, false),
        png_format(2, 1, 4, 2, false),
    ] {
        assert_eq!(
            msgs(&{
                let mut b = photos("DIC + ACDM v2.0");
                b.insert(png.clone(), bad);
                b
            }),
            ["not a PNG image"]
        );
    }
    let end = PNG.len() - 7;
    let no_pixels = [&PNG[..end], b"IEND"].concat();
    let found = with(no_pixels);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].message, "not a PNG image");
}

/// A file that starts with the first line of a Git LFS pointer and is over
/// 1024 bytes is not a pointer: the validator does not read it whole.
#[test]
fn a_large_file_with_a_pointer_line_is_not_read() {
    use std::io::{Seek, SeekFrom, Write};
    let jpg = format!("07_fig_setup/fig_setup_{NAME}.jpg");
    let dir = tempfile::tempdir().unwrap();
    // `len` bytes: the pointer line, then NUL bytes that take no time to
    // write, then a size line of 4301 digits. The check of a pointer returns
    // `Err` for that line, so `Ok` tells that the file was not read.
    let check_len = |len: u64| {
        let mut files = Vec::new();
        for (n, (p, data)) in photos("DIC + ACDM v2.0").iter().enumerate() {
            let local = dir.path().join(format!("file-{n}"));
            std::fs::write(&local, data).unwrap();
            if *p == jpg {
                let tail = format!("\nsize {}\n", "9".repeat(4301));
                let mut file = std::fs::File::create(&local).unwrap();
                file.write_all(LFS_POINTER).unwrap();
                file.seek(SeekFrom::Start(len - tail.len() as u64)).unwrap();
                file.write_all(tail.as_bytes()).unwrap();
                assert_eq!(file.metadata().unwrap().len(), len);
            }
            files.push((p.clone(), local));
        }
        check_submission(&files, &DATASET, None)
    };
    let messages = |len| -> Vec<String> {
        let issues = check_len(len).unwrap();
        assert!(
            issues
                .iter()
                .all(|i| i.file.as_deref() == Some(jpg.as_str()))
        );
        issues.into_iter().map(|i| i.message).collect()
    };
    assert_eq!(
        messages(1 << 30),
        ["photo larger than 20 MB", "not a JPG image"]
    );
    assert_eq!(messages(5000), ["not a JPG image"]);

    // The limit: a pointer of 1024 bytes passes, one of 1025 bytes does not.
    let padded = |len: usize| {
        let mut pointer = lfs_pointer(1000);
        pointer.resize(len, b'\n');
        let mut b = photos("DIC + ACDM v2.0");
        b.insert(jpg.clone(), pointer);
        check(&b)
    };
    clean(padded(MAX_POINTER_BYTES as usize));
    let issues = padded(MAX_POINTER_BYTES as usize + 1);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].message, "not a JPG image");
}

/// The pixel count comes from the header: no test writes a large image.
#[test]
fn photo_pixel_limit() {
    let jpg = format!("07_fig_setup/fig_setup_{NAME}.jpg");
    let png = format!("09_fig_materials/fig_mat_{NAME}.png");
    let with = |jpeg: Vec<u8>, image: Vec<u8>| {
        let mut b = photos("DIC + ACDM v2.0");
        b.insert(jpg.clone(), jpeg);
        b.insert(png.clone(), image);
        check(&b)
    };
    // A grey PNG of 8 bits has 1 byte a pixel: the pixel cap comes first.
    let grey = |w, h| png_format(w, h, 8, 0, false);
    // The largest photo of the dataset (40.2 megapixels), and the limit.
    clean(with(jpeg_header(8177, 4921), grey(8177, 4921)));
    clean(with(jpeg_header(10_000, 5000), grey(50_000_000, 1)));
    let issues = with(jpeg_header(10_000, 5001), grey(50_000_001, 1));
    let found: Vec<_> = issues
        .iter()
        .map(|i| (i.file.as_deref().unwrap(), i.message.as_str(), i.severity))
        .collect();
    let expected = [
        (
            jpg.as_str(),
            "photo too large: 10000 x 5001 pixels (max 50 megapixels)",
            "error",
        ),
        (
            png.as_str(),
            "photo too large: 50000001 x 1 pixels (max 50 megapixels)",
            "error",
        ),
    ];
    assert_eq!(found, expected);
    // The SOF header comes after segments that the check skips: a segment
    // without content, and one of the largest size.
    let mut late = b"\xff\xd8\xff\xfe\0\x02\xff\xe1\xff\xff".to_vec();
    late.resize(late.len() + 0xfffd, 0);
    late.extend(&jpeg_header(10_000, 5001)[2..]);
    let issues = with(late, PNG.to_vec());
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert!(
        issues[0]
            .message
            .starts_with("photo too large: 10000 x 5001")
    );
}

/// A Git LFS pointer has no header: no pixel check, also with the web
/// versions beside it.
#[test]
fn lfs_pointers_pass_the_pixel_check() {
    let mut b = photos("DIC + ACDM v2.0");
    for (p, d) in b.iter_mut() {
        if p.contains("fig_") {
            *d = lfs_pointer(MAX_PHOTO_BYTES);
        }
    }
    clean(check(&b));
}

/// Write the bundle to a folder, set the length of the file `path` to `len`
/// bytes, and check it. A longer file gets NUL bytes, which take no time to
/// write. If the validator reads them, they make one field over the limit of
/// the CSV reader, and the check returns `Err`.
fn check_with_len(bundle: &Kit, path: &str, len: u64) -> Result<Vec<Issue>, String> {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    for (n, (p, data)) in bundle.iter().enumerate() {
        let local = dir.path().join(format!("file-{n}"));
        std::fs::write(&local, data).unwrap();
        if p == path {
            let file = std::fs::File::options().write(true).open(&local).unwrap();
            file.set_len(len).unwrap();
        }
        files.push((p.clone(), local));
    }
    check_submission(&files, &DATASET, None)
}

#[test]
fn csv_over_the_cap_is_not_read() {
    let curve = format!("02_fd_curve/fd_curve_{NAME}.csv");
    let mut bundle = starter();
    bundle.insert(REFERENCES_CSV.into(), refs(&[]));
    assert!(bundle.contains_key(&curve));
    for path in [DATABASE_CSV, REFERENCES_CSV, curve.as_str()] {
        // The control: the same file one byte shorter is read.
        let read = check_with_len(&bundle, path, MAX_CSV_BYTES);
        assert!(read.unwrap_err().contains("field limit"), "{path}");
        let issues = check_with_len(&bundle, path, MAX_CSV_BYTES + 1).unwrap();
        assert_eq!(issues.len(), 1, "{path}: {issues:?}");
        let i = &issues[0];
        assert_eq!(i.message, "CSV too large: 17 MiB (max 16 MiB)");
        assert_eq!(i.file.as_deref(), Some(path));
        assert_eq!((i.row, i.severity), (None, "error"));
    }
    let issues = check_with_len(&bundle, &curve, 300 << 20).unwrap();
    assert_eq!(issues[0].message, "CSV too large: 300 MiB (max 16 MiB)");
}

/// The bytes do not limit the memory: a short row or cell costs more than
/// its text. The reader stops at the cap, also inside one long row.
#[test]
fn csv_over_the_cell_cap_is_not_parsed() {
    let cells = |text: &str, max| parse_capped(text, max).unwrap().map(|rows| rows.len());
    assert_eq!(cells("a,b\nc,d\n", 4), Some(2));
    assert_eq!(cells("a,b\nc,d\n", 3), None);
    assert_eq!(cells("a,b,c,d", 3), None);
    // A row without a cell counts as one cell.
    assert_eq!(cells("\n\n\n", 3), Some(3));
    assert_eq!(cells("\n\n\n\n", 3), None);
    assert_eq!(cells("\"a\nb\",c\n", 2), Some(1));

    let curve = format!("02_fd_curve/fd_curve_{NAME}.csv");
    let head = "drift [%],horizontal_force [kN]\n";
    let rows = |n: usize| [head, &"1,2\n".repeat(n)].concat().into_bytes();
    let mut bundle = starter();
    bundle.insert(curve.clone(), rows(MAX_CSV_CELLS / 2 - 1));
    clean(check(&bundle));
    let message = "CSV too large: more than 1000000 cells";
    let over = [
        (curve.as_str(), rows(MAX_CSV_CELLS / 2)),
        (curve.as_str(), vec![b','; MAX_CSV_CELLS]),
        (curve.as_str(), vec![b'\n'; MAX_CSV_CELLS + 1]),
        (DATABASE_CSV, vec![b','; MAX_CSV_CELLS]),
        (REFERENCES_CSV, vec![b','; MAX_CSV_CELLS]),
    ];
    for (path, data) in over {
        let mut bundle = starter();
        bundle.insert(path.into(), data);
        let issues = check(&bundle);
        assert_eq!(issues.len(), 1, "{path}: {issues:?}");
        assert_eq!(issues[0].message, message);
        assert_eq!(issues[0].file.as_deref(), Some(path));
        assert_eq!((issues[0].row, issues[0].severity), (None, "error"));
    }
}

/// A file keeps its first 1000 issues, and one more that tells so.
#[test]
fn issues_over_the_cap_of_a_file_are_not_kept() {
    let more = "more than 1000 issues in this file: the others are not shown";
    let curve = format!("02_fd_curve/fd_curve_{NAME}.csv");
    let other = format!("03_envelope_Pavia/envelope_{NAME}_neg.csv");
    let head = "drift [%],horizontal_force [kN]\n";
    let bad = |n: usize| [head, &"1,x\n".repeat(n)].concat().into_bytes();
    let of = |issues: &[Issue], file: &str| -> Vec<Issue> {
        let mine = issues.iter().filter(|i| i.file.as_deref() == Some(file));
        mine.cloned().collect()
    };

    // At the cap: each issue, and no more.
    let mut bundle = starter();
    bundle.insert(curve.clone(), bad(MAX_ISSUES_PER_FILE));
    let issues = check(&bundle);
    assert_eq!(issues.len(), MAX_ISSUES_PER_FILE);
    assert!(issues.iter().all(|i| i.message == "expected 2 numbers"));

    // Over the cap, and one issue in another file, which is kept.
    bundle.insert(curve.clone(), bad(MAX_ISSUES_PER_FILE + 500));
    bundle.insert(other.clone(), bad(1));
    let issues = check(&bundle);
    let mine = of(&issues, &curve);
    assert_eq!(mine.len(), MAX_ISSUES_PER_FILE + 1);
    for (n, i) in mine[..MAX_ISSUES_PER_FILE].iter().enumerate() {
        assert_eq!(
            (i.message.as_str(), i.row),
            ("expected 2 numbers", Some(n as u32 + 2))
        );
    }
    let last = mine.last().unwrap();
    assert_eq!(last.message, more);
    assert_eq!((last.row, last.severity), (None, "error"));
    assert_eq!((last.column.as_ref(), last.value.as_ref()), (None, None));
    let others = of(&issues, &other);
    assert_eq!(others.len(), 2, "{others:?}");
    assert_eq!(issues.len(), mine.len() + others.len());

    // The Database CSV: the specimens after the cap are still known, so the
    // photo of the last one is accepted.
    let mut ex = example();
    for flag in ["F-d data", "Env curve", "Bil curve"] {
        ex[col(flag)] = "No".into();
    }
    ex[N_ID] = "7".into();
    let mut all = HEADER.clone();
    for i in 0..MAX_ISSUES_PER_FILE + 100 {
        let mut row = ex.clone();
        row[SPECIMEN] = format!("{NAME}-{i}");
        all.push(row);
    }
    let mut b = Kit::from([(DATABASE_CSV.to_string(), csv(&all))]);
    let last = MAX_ISSUES_PER_FILE + 99;
    b.insert(
        format!("07_fig_setup/fig_setup_{NAME}-{last}.jpg"),
        JPEG.to_vec(),
    );
    let issues = check(&b);
    assert_eq!(issues.len(), MAX_ISSUES_PER_FILE + 1, "{:?}", issues.last());
    assert!(
        issues
            .iter()
            .all(|i| i.file.as_deref() == Some(DATABASE_CSV))
    );
    // Two issues for each row: the N_id, and a warning for the flag.
    assert!(issues[0].message.starts_with("leave N_id"));
    assert_eq!(issues[MAX_ISSUES_PER_FILE - 1].row, Some(504));
    assert_eq!(issues.last().unwrap().message, more);

    // The References CSV.
    let rows = vec![reference("Doe2027", ""); MAX_ISSUES_PER_FILE + 2];
    let mut b = starter();
    b.insert(REFERENCES_CSV.into(), refs(&rows));
    let issues = check(&b);
    assert_eq!(issues.len(), MAX_ISSUES_PER_FILE + 1);
    assert!(
        issues
            .iter()
            .all(|i| i.file.as_deref() == Some(REFERENCES_CSV))
    );
    assert_eq!(issues[0].message, "Reference ID repeated in the file");
    assert_eq!(issues.last().unwrap().message, more);
}

/// A check keeps its first 10 000 issues, and one more without a file that
/// tells so. It then stops: it does not read the next curves.
#[test]
fn issues_over_the_cap_of_a_check_are_not_kept() {
    let head = "drift [%],horizontal_force [kN]\n";
    let bad = [head, &"1,x\n".repeat(MAX_ISSUES_PER_FILE - 1)].concat();
    let dir = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    let mut add = |path: String, data: Option<&[u8]>| {
        let local = dir.path().join(format!("file-{}", files.len()));
        if let Some(data) = data {
            std::fs::write(&local, data).unwrap();
        }
        files.push((path, local));
    };
    let database = &starter()[DATABASE_CSV];
    add(DATABASE_CSV.into(), Some(database));
    // 10 curves with 1000 issues each: 1 issue of the file name and 999 of
    // the rows. With the issue of the name of the last curve below, that is
    // 10 001 issues.
    for n in 0..10 {
        add(
            format!("02_fd_curve/fd_curve_a{n:02}.csv"),
            Some(bad.as_bytes()),
        );
    }
    // The local file of the last curve does not exist: a read gives `Err`.
    add("06_bilinear_curve_EPFL/bilinear_z_neg.csv".into(), None);
    let issues = check_submission(&files, &DATASET, None).unwrap();
    assert_eq!(issues.len(), MAX_ISSUES + 1);
    let kept = &issues[..MAX_ISSUES];
    assert!(
        kept.iter()
            .all(|i| i.file.is_some() && !i.message.starts_with("more than"))
    );
    let last = issues.last().unwrap();
    assert_eq!(
        last.message,
        "more than 10000 issues in this submission: the others are not shown"
    );
    assert_eq!(
        (last.file.as_ref(), last.row, last.severity),
        (None, None, "error")
    );
    // The control: with one curve less, the check is under the cap, and
    // reads the last curve.
    files.remove(10);
    assert!(
        check_submission(&files, &DATASET, None)
            .unwrap_err()
            .contains("could not read")
    );
}

/// A JPEG is decoded at a reduced scale only when both sides allow it. A
/// narrow photo is decoded at full scale: the cap of 80 MB of pixels refuses
/// it under 50 megapixels.
#[test]
fn jpeg_decoded_size_limit() {
    let jpg = format!("07_fig_setup/fig_setup_{NAME}.jpg");
    let with = |w, h| {
        let mut b = photos("DIC + ACDM v2.0");
        b.insert(jpg.clone(), jpeg_header(w, h));
        check(&b)
    };
    // Full scale: 1920 x 13888 x 3 bytes is under 80 MB.
    clean(with(1920, 13888));
    // 50 megapixels at 1/2 scale: 37.5 MB.
    clean(with(3840, 13020));
    let cases = [
        (1920, 13889, "full scale to 81 MB"),
        (1920, 16383, "full scale to 95 MB"),
        (3051, 16383, "full scale to 150 MB"),
        (3839, 6947, "full scale to 81 MB"),
    ];
    for (w, h, decoded) in cases {
        let issues = with(w, h);
        let wanted = format!(
            "photo too large for its shape: {w} x {h} pixels is decoded at {decoded} of pixels \
             (max 80 MB): send a smaller photo"
        );
        assert_eq!(issues.len(), 1, "{issues:?}");
        assert_eq!(issues[0].message, wanted);
        assert_eq!(issues[0].file.as_deref(), Some(jpg.as_str()));
        assert_eq!(issues[0].severity, "error");
    }
}

/// A CSV of exactly the cap is read and checked as any other.
#[test]
fn csv_at_the_cap_is_read() {
    let curve = format!("02_fd_curve/fd_curve_{NAME}.csv");
    let mut data = b"drift [%],horizontal_force [kN]\n0,0\n1,x\n".to_vec();
    // Blank lines of spaces up to the cap: the check skips them.
    let line = [vec![b' '; 99_999], vec![b'\n']].concat();
    while (data.len() as u64) < MAX_CSV_BYTES {
        let left = MAX_CSV_BYTES as usize - data.len();
        data.extend(&line[line.len() - left.min(line.len())..]);
    }
    assert_eq!(data.len() as u64, MAX_CSV_BYTES);
    let mut bundle = starter();
    bundle.insert(curve.clone(), data);
    let issues = check(&bundle);
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].message, "expected 2 numbers");
    assert_eq!(
        (issues[0].file.as_deref(), issues[0].row),
        (Some(curve.as_str()), Some(3))
    );
}

#[test]
fn pointer_sizes() {
    assert_eq!(pointer_size(&lfs_pointer(12)), Ok(Some(12)));
    assert_eq!(pointer_size(b"size x\rsize 7\x0csize 8"), Ok(Some(7)));
    assert_eq!(pointer_size(b"size \nsize 1 \n size 2\n"), Ok(None));
    let nines = |n: usize| format!("size {}", "9".repeat(n)).into_bytes();
    assert_eq!(pointer_size(&nines(4300)), Ok(Some(u64::MAX)));
    assert!(pointer_size(&nines(4301)).is_err());
}

/// Python counts the reads of each file. Here: the check does not open the
/// README (its local file does not exist), and reads the header of a photo
/// (see `check_photos`).
#[test]
fn each_file_is_read_once_at_most() {
    let dir = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    for (n, (path, data)) in photos("DIC + ACDM v2.0").iter().enumerate() {
        let local = dir.path().join(format!("file-{n}"));
        if path != "README.txt" {
            std::fs::write(&local, data).unwrap();
        }
        files.push((path.clone(), local));
    }
    clean(check_submission(&files, &DATASET, None).unwrap());
}

#[test]
fn crack_photo_without_a_method_is_an_error() {
    let m = msgs(&photos(""));
    assert!(m.len() == 1 && m[0].contains("names no method"), "{m:?}");
}

/// Without Git LFS the upload skips the photos. With it, it takes them.
/// `upload::read_upload` has no skip list: only the globs are checked.
#[test]
fn upload_lists() {
    use crate::upload::fnmatch;
    let photo = format!("07_fig_setup/fig_setup_{NAME}.JPG");
    assert!(ALLOW.iter().any(|g| fnmatch(DATABASE_CSV, g)));
    assert!(!ALLOW.iter().any(|g| fnmatch(&photo, g)));
    assert!(SKIP.iter().any(|g| fnmatch(&photo, g)));
    let allow = allow_photos();
    assert_eq!(allow.len(), 20);
    assert!(allow.iter().any(|g| fnmatch(&photo.to_lowercase(), g)));
}
