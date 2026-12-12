"""Build benchmark submissions of N tests from one real submission folder.

    python bench/make_datasets.py SOURCE OUT [N ...]

SOURCE is a submission folder (the Submit page's starter kit, filled in).
For each N, OUT gets `nN/` (folder form) and `nN.zip` (zip form), plus
`datasets.csv` with the size and file count of each.

Test i of N is source test i mod 10 (in Database row order). The first copy
keeps its specimen name. Copy k >= 2 adds `_rk` to the specimen name, in the
Database row and in each file name.

Each photo copy gets a JPEG comment segment with its new name, so its SHA256
differs. Without this, the LFS store sends each photo once, whatever N is, and
the LFS bytes do not grow with N. The pixels stay the same, so the WebP web
versions of all copies are identical and the LFS store sends those once.
"""

import csv
import io
import shutil
import sys
import zipfile
from pathlib import Path

DATABASE_CSV = "ModernMasonryDatabase_EIA_Database.csv"
SPECIMEN = 4  # 0-based column of the specimen name
DEFAULT_NS = (1, 3, 4, 10, 14, 15, 20, 50, 80)


def read_rows(data: bytes) -> list[list[str]]:
    return list(csv.reader(io.StringIO(data.decode("utf-8-sig"))))


def write_rows(rows: list[list[str]]) -> bytes:
    out = io.StringIO()
    csv.writer(out, lineterminator="\r\n").writerows(rows)
    return ("﻿" + out.getvalue()).encode()


def renamed(path: str, old: str, new: str) -> str | None:
    """`path` with the specimen `old` renamed `new`, or None if the file
    is not one of `old`'s files (fig_setup_<old>.jpg, envelope_<old>_neg.csv)."""
    folder, _, name = path.rpartition("/")
    for end in (".", "_"):
        key = f"_{old}{end}"
        if key in name:
            return f"{folder}/{name.replace(key, f'_{new}{end}', 1)}"
    return None


def tagged(data: bytes, tag: str) -> bytes:
    """A JPEG with a comment segment (COM) after its start marker."""
    if not data.startswith(b"\xff\xd8"):
        return data
    text = f"bench {tag}".encode()
    return data[:2] + b"\xff\xfe" + (len(text) + 2).to_bytes(2, "big") + text + data[2:]


def build(source: Path, n: int) -> dict[str, bytes]:
    files = {
        p.relative_to(source).as_posix(): p
        for p in sorted(source.rglob("*"))
        if p.is_file() and not p.name.startswith(".")
    }
    rows = read_rows(files.pop(DATABASE_CSV).read_bytes())
    header, tests = rows[:4], [r for r in rows[4:] if any(c.strip() for c in r)]
    # Longest name first: a name is never matched inside a longer one.
    names = sorted((r[SPECIMEN].strip() for r in tests), key=len, reverse=True)
    own: dict[str, list[str]] = {s: [] for s in names}
    shared = []
    for path in files:
        s = next((s for s in names if renamed(path, s, s)), None)
        (own[s] if s else shared).append(path)

    out = {p: files[p].read_bytes() for p in shared}
    new_rows = []
    for i in range(n):
        row = list(tests[i % len(tests)])
        old, k = row[SPECIMEN].strip(), i // len(tests) + 1
        new = old if k == 1 else f"{old}_r{k}"
        row[SPECIMEN] = new
        new_rows.append(row)
        for path in own[old]:
            data = files[path].read_bytes()
            out[renamed(path, old, new)] = data if k == 1 else tagged(data, new)
    out[DATABASE_CSV] = write_rows(header + new_rows)
    return out


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print(__doc__)
        return 2
    source, out = Path(argv[0]), Path(argv[1])
    ns = [int(a) for a in argv[2:]] or list(DEFAULT_NS)
    out.mkdir(parents=True, exist_ok=True)
    table = []
    for n in ns:
        bundle = build(source, n)
        name = f"n{n}"
        folder = out / name
        shutil.rmtree(folder, ignore_errors=True)
        for path, data in bundle.items():
            (folder / path).parent.mkdir(parents=True, exist_ok=True)
            (folder / path).write_bytes(data)
        # Like a zip of the folder made by the file manager: one top folder.
        with zipfile.ZipFile(out / f"{name}.zip", "w", zipfile.ZIP_DEFLATED) as z:
            for path, data in sorted(bundle.items()):
                z.writestr(f"{name}/{path}", data)
        size = sum(len(d) for d in bundle.values())
        table.append((name, n, "folder", len(bundle), size))
        table.append((name, n, "zip", 1, (out / f"{name}.zip").stat().st_size))
        print(f"{name}: {len(bundle)} files, {size / 2**20:.1f} MiB")
    with open(out / "datasets.csv", "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(["dataset", "tests", "form", "parts", "bytes"])
        w.writerows(table)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
