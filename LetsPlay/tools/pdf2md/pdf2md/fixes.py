"""Page corrections that survive reconversion.

`.md/<stem>/fixes/pNNNN.md` replaces page N in the assembled book. The first line
is a header comment recording the PDF's sha256 and the pdf2md version; a fix made
for a different PDF (sha256 mismatch) is ignored. Fixes stay local (gitignored
with the rest of the converted book).
"""

import os
import re

from .audit import ANCHOR_RE, split_pages

HEADER_RE = re.compile(r"^<!-- pdf2md-fix (.*?) -->\n?")


def backup(book_dir, reason):
    """Copy fixes/ (and review/ decisions) to backups/<time>-<reason>/ before a
    reconversion or a PDF change. Returns the backup path or None."""
    import shutil
    import time

    src = os.path.join(book_dir, "fixes")
    if not os.path.isdir(src) or not os.listdir(src):
        return None
    dst = os.path.join(book_dir, "backups", time.strftime("%Y%m%d-%H%M%S") + "-" + reason)
    n = 1
    while os.path.exists(dst):
        n += 1
        dst = dst.rstrip("0123456789").rstrip("-") + f"-{n}"
    shutil.copytree(src, os.path.join(dst, "fixes"))
    return dst


def header(sha256, tool, engine, extra=None):
    parts = [f"sha256={sha256}", f"tool={tool}", f"engine={engine}"]
    for k, v in (extra or {}).items():
        if v is not None and v != "":
            parts.append(f"{k}={v}")
    return f"<!-- pdf2md-fix {' '.join(parts)} -->\n"


def read_fix(path):
    with open(path, encoding="utf-8") as f:
        text = f.read()
    m = HEADER_RE.match(text)
    meta = dict(kv.split("=", 1) for kv in m.group(1).split() if "=" in kv) if m else {}
    return meta, text[m.end():] if m else text


def write_fix(path, sha256, tool, engine, md, extra=None):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    tmp = path + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        f.write(header(sha256, tool, engine, extra=extra) + md.rstrip() + "\n")
    os.replace(tmp, path)


def load_fixes(book_dir, sha256):
    d = os.path.join(book_dir, "fixes")
    out = {}
    if not os.path.isdir(d):
        return out
    for name in sorted(os.listdir(d)):
        m = re.fullmatch(r"p(\d{4})\.md", name)
        if not m:
            continue
        meta, md = read_fix(os.path.join(d, name))
        if meta.get("sha256") == sha256:
            out[int(m.group(1))] = md
    return out


def validate_release_fixes(book_dir, sha256):
    """Validate every stored fix under `fixes/pNNNN.md` against §4.2 release rules.

    Rejects:
      - stale fixes (pdf sha256 mismatch)
      - plain manual `fix` entries lacking `mode=release`
      - missing or mismatched `output_sha256` (tampered/forged body)
      - missing matching `accepted` record in `fixes/release-decisions.jsonl`

    Returns `(valid_fixes_by_page, errors)`.
    """
    import hashlib
    import json

    d = os.path.join(book_dir, "fixes")
    valid, errors = {}, []
    if not os.path.isdir(d):
        return valid, errors

    decisions = {}
    dec_path = os.path.join(d, "release-decisions.jsonl")
    if os.path.isfile(dec_path):
        with open(dec_path, encoding="utf-8") as f:
            for ln in f:
                ln = ln.strip()
                if not ln:
                    continue
                try:
                    rec = json.loads(ln)
                except ValueError:
                    continue
                if rec.get("status") == "accepted" and rec.get("mode") == "release":
                    decisions[(rec.get("page"), rec.get("output_sha256"))] = rec

    for name in sorted(os.listdir(d)):
        m = re.fullmatch(r"p(\d{4})\.md", name)
        if not m:
            continue
        p = int(m.group(1))
        meta, md = read_fix(os.path.join(d, name))
        if meta.get("sha256") != sha256:
            errors.append(f"p.{p}: stale fix (pdf sha256 mismatch)")
            continue
        if meta.get("mode") != "release" or meta.get("verdict") != "accepted":
            errors.append(f"p.{p}: fix was not approved by release gate (mode={meta.get('mode')!r})")
            continue
        actual_sha = hashlib.sha256((md.rstrip() + "\n").encode("utf-8")).hexdigest()
        if meta.get("output_sha256") != actual_sha:
            errors.append(f"p.{p}: output_sha256 mismatch (header vs body)")
            continue
        if (p, actual_sha) not in decisions:
            errors.append(f"p.{p}: missing accepted decision record in release-decisions.jsonl")
            continue
        valid[p] = md
    return valid, errors


IMG_RE = re.compile(r"!\[[^\]]*\]\(img/[^)]+\)")


def refresh_fix(fix, generated):
    """Carry newer converter output into a stored fix without losing the fix:
    image links and room-key headings the fix does not have yet."""
    from . import headings, rooms

    fix = "\n".join(headings.promote_room_lines(fix.split("\n")))
    gen_lines = generated.split("\n")
    pairs = []
    for i, ln in enumerate(gen_lines):
        m = headings.HEADING_RE.match(ln)
        if m and re.match(r"[A-Z]{1,2}\d{1,3}[a-z]?:", m.group(2)):
            follow = next((x for x in gen_lines[i + 1:] if x.strip() and not x.startswith("#")), "")
            pairs.append((m.group(2), follow))
    fix, _ = rooms.add_missing_rooms(fix, pairs)
    missing = [im for im in IMG_RE.findall(generated) if im.split("](")[1] not in fix]
    if missing:
        fix = fix.rstrip() + "\n\n" + "\n\n".join(missing)
    return fix


def apply_fixes(md, fixes, refresh=False):
    """Replace fixed pages in assembled markdown (anchors are kept). With
    `refresh`, image links and room headings from the new conversion are
    merged into the fix (the stored fix file itself is not changed)."""
    if not fixes:
        return md
    first = ANCHOR_RE.search(md)
    if not first:
        return md
    head, pages = md[:first.start()], split_pages(md)
    parts = []
    for p, text in pages.items():
        if p in fixes:
            fix = fixes[p].strip()
            if refresh:
                fix = refresh_fix(fix, text)
            if not fix.startswith(f'<a id="p{p}"></a>'):
                fix = f'<a id="p{p}"></a>\n' + fix
            text = fix + "\n\n"
        parts.append(text)
    return head + "".join(parts)
