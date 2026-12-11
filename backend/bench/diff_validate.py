"""Differential check of the Rust validator against the Python one.

Runs `mmw_data.validate.check_submission` and `eesd-import validate` on each
folder, sorts the two issue lists the same way, and compares them.

    python -I bench/diff_validate.py --rust target/release/eesd-import \
        --dataset DATASET.csv [--references REFERENCES.csv] FOLDER...

Needs `mmw-data` (tools-0.4.1) in the Python environment. A folder is read as
the validator's bundle: every file under it, by its relative path. When Python
raises an exception, the Rust command must exit with code 2.
Exit code 0: every folder gives the same list.
"""

import argparse
import json
import subprocess
import sys
from dataclasses import asdict
from pathlib import Path

from enacit4r_contrib.bundle import FileBundle
from mmw_data.validate import check_submission


def key(issue: dict) -> str:
    return json.dumps(issue, sort_keys=True)


def python_issues(folder: Path, dataset: bytes, references: bytes | None):
    files = {p.relative_to(folder).as_posix(): p for p in folder.rglob("*") if p.is_file()}
    try:
        issues = check_submission(FileBundle(folder, files), dataset, references)
    except Exception as e:  # the Rust command gives exit code 2 for these
        return f"raises {type(e).__name__}"
    return sorted((asdict(i) for i in issues), key=key)


def rust_issues(binary: Path, folder: Path, dataset: Path, references: Path | None):
    cmd = [str(binary), "validate", str(folder), str(dataset)]
    run = subprocess.run(cmd + ([str(references)] if references else []), capture_output=True)
    if run.returncode == 2:
        return "raises", run.stderr.decode().strip()
    issues = json.loads(run.stdout)
    errors = any(i["severity"] == "error" for i in issues)
    assert run.returncode == int(errors), (run.returncode, run.stderr)
    return sorted(issues, key=key), ""


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--rust", type=Path, required=True)
    ap.add_argument("--dataset", type=Path, required=True)
    ap.add_argument("--references", type=Path)
    ap.add_argument("--show", action="store_true", help="print the issues of each folder")
    ap.add_argument("folders", type=Path, nargs="+")
    a = ap.parse_args()
    dataset = a.dataset.read_bytes()
    references = a.references.read_bytes() if a.references else None
    different = 0
    for folder in a.folders:
        py = python_issues(folder, dataset, references)
        rs, note = rust_issues(a.rust, folder, a.dataset, a.references)
        if isinstance(py, str) or isinstance(rs, str):
            same = isinstance(py, str) and isinstance(rs, str)
            counts = f"python {py if isinstance(py, str) else len(py)}, rust {note or len(rs)}"
        else:
            same = py == rs
            n = {s: sum(i["severity"] == s for i in py) for s in ("error", "warning")}
            counts = (
                f"python {len(py)} ({n['error']} errors, {n['warning']} warnings),"
                f" rust {len(rs)}"
            )
        different += not same
        print(f"{'same' if same else 'DIFFERENT'}  {folder.name}: {counts}")
        if a.show and not isinstance(py, str):
            for i in py:
                print("   ", key(i)[:200])
        if not same and not isinstance(py, str) and not isinstance(rs, str):
            for i in py:
                if i not in rs:
                    print("  python only:", key(i))
            for i in rs:
                if i not in py:
                    print("  rust only:  ", key(i))
    print(f"{len(a.folders) - different} of {len(a.folders)} folders give the same issues")
    return 1 if different else 0


if __name__ == "__main__":
    sys.exit(main())
