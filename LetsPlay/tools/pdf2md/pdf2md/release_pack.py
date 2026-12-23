"""Offline release-mode validation, sanitization, digesting, and whitelist ZIP packaging (§3.3, §4.2)."""

import copy
import hashlib
import json
import os
import re
import zipfile

from PIL import Image

from . import audit, statblocks

FORBIDDEN_EXACT = {"audit.json", "proofread-report.md", "manifest.json", "headings.json"}
FORBIDDEN_DIRS = {"pages", "fixes", "backups", "review"}
IMG_LINK_RE = re.compile(r"!\[[^\]]*\]\(([^)]+)\)")
CHECK_PDF_RE = re.compile(r"<!--\s*check PDF", re.I)
INFERRED_RE = re.compile(r"<!--\s*inferred:", re.I)
LOCAL_PATH_RE = re.compile(r"(?:^/Users/|^/Volumes/|^/home/|^[A-Za-z]:\\)")


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def sha256_file(path: str) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def validate_rel_path(rel_path: str) -> None:
    if not rel_path or rel_path.startswith("/") or "\\" in rel_path:
        raise ValueError(f"invalid relative path: {rel_path!r}")
    parts = rel_path.split("/")
    for seg in parts:
        if not seg or seg in (".", "..") or any(ord(c) < 32 for c in seg):
            raise ValueError(f"unsafe path segment in {rel_path!r}")


def sanitize_index_json(idx: dict) -> dict:
    """Return a deep copy of `index.json` stripped of top-level `pdf` and any local paths."""
    clean = copy.deepcopy(idx)
    clean.pop("pdf", None)
    # Also strip any nested pdf filename or local path leaks inside intake/etc.
    def _scrub(obj):
        if isinstance(obj, dict):
            out = {}
            for k, v in obj.items():
                if k == "pdf":
                    continue
                if isinstance(v, str) and (v.lower().endswith(".pdf") or LOCAL_PATH_RE.search(v)):
                    continue
                out[k] = _scrub(v)
            return out
        if isinstance(obj, list):
            return [_scrub(x) for x in obj]
        return obj

    return _scrub(clean)


def compute_content_digest(pages_md_rel: str, pages_md_bytes: bytes, index_json_rel: str, index_json_bytes: bytes) -> str:
    """Compute §3.3 `content_digest` over final `.pages.md` and sanitized `index.json`.

    Sorted by relative path UTF-8 bytes ascending:
      `<rel_path>\\x00<sha256_hex>\\n`
    """
    entries = [
        (pages_md_rel, sha256_bytes(pages_md_bytes)),
        (index_json_rel, sha256_bytes(index_json_bytes)),
    ]
    for rel, _ in entries:
        validate_rel_path(rel)
    entries.sort(key=lambda kv: kv[0].encode("utf-8"))
    payload = b"".join(f"{rel}\x00{digest}\n".encode("utf-8") for rel, digest in entries)
    return sha256_bytes(payload)


def check_book_consistency(
    pages_md: str,
    source_pages: int,
    index_dir: str,
    index_json: dict | None = None,
    dispositions: dict | None = None,
    verify_images: bool = True,
) -> dict:
    """Run §4.2 full-book consistency checks.

    Checks:
      1. `<a id="pN"></a>` anchors strictly contiguous 1..source_pages, unique, ordered.
      2. Zero `<!-- check PDF -->` and zero unverified `<!-- inferred: ... -->`.
      3. All Markdown image references resolve to existing decodable images under `index_dir`.
      4. All `statblock_checks` fail/incomplete items accounted for in `dispositions`
         (unresolved == 0), preserving original warning counts.
    """
    errors = []
    anchors = [int(x) for x in audit.ANCHOR_RE.findall(pages_md)]
    expected = list(range(1, source_pages + 1))
    if anchors != expected:
        missing = sorted(set(expected) - set(anchors))
        dups = sorted({x for x in anchors if anchors.count(x) > 1})
        out_of_order = anchors != sorted(anchors)
        errors.append(
            f"anchor mismatch: got {len(anchors)} vs expected {source_pages} "
            f"(missing={missing[:10]}, dups={dups[:10]}, out_of_order={out_of_order})"
        )

    check_pdf_hits = len(CHECK_PDF_RE.findall(pages_md))
    inferred_hits = len(INFERRED_RE.findall(pages_md))
    if check_pdf_hits:
        errors.append(f"residual <!-- check PDF --> markers: {check_pdf_hits}")
    if inferred_hits:
        errors.append(f"residual unverified <!-- inferred: --> markers: {inferred_hits}")

    img_links = sorted(set(IMG_LINK_RE.findall(pages_md)))
    broken_links = []
    undecodable = []
    for rel in img_links:
        if rel.startswith("/") or ".." in rel.split("/"):
            broken_links.append(rel)
            continue
        full = os.path.join(index_dir, rel)
        if not os.path.isfile(full):
            broken_links.append(rel)
        elif verify_images:
            try:
                with Image.open(full) as im:
                    im.verify()
            except Exception:
                undecodable.append(rel)
    if broken_links:
        errors.append(f"broken image links ({len(broken_links)}): {broken_links[:10]}")
    if undecodable:
        errors.append(f"undecodable images ({len(undecodable)}): {undecodable[:10]}")

    # Statblock disposition accounting
    sb_checks = (index_json or {}).get("statblock_checks", [])
    sb_warns = [c for c in sb_checks if c.get("status") in ("fail", "incomplete")]
    disp_map = dispositions or {}
    unresolved = []
    disp_counts = {}
    for w in sb_warns:
        key = f"p{w.get('page')}:{w.get('name') or ''}"
        alt_key = f"p{w.get('page')}"
        d = disp_map.get(key) or disp_map.get(alt_key)
        if not d:
            unresolved.append(key)
        else:
            cat = d.get("category", "unknown")
            disp_counts[cat] = disp_counts.get(cat, 0) + 1
    if unresolved:
        errors.append(f"unresolved statblock warnings ({len(unresolved)}): {unresolved[:10]}")

    return {
        "ok": not errors,
        "errors": errors,
        "anchors_count": len(anchors),
        "source_pages": source_pages,
        "check_pdf_count": check_pdf_hits,
        "inferred_count": inferred_hits,
        "image_links_count": len(img_links),
        "broken_links": broken_links,
        "undecodable_images": undecodable,
        "statblock_total": len(sb_checks),
        "statblock_warnings_original": len(sb_warns),
        "statblock_dispositions": disp_counts,
        "statblock_unresolved": len(unresolved),
    }


def build_structured_json(book_slug: str, sanitized_index: dict, content_digest: str) -> dict:
    """Build `index/structured.json` v1 with `content_digest` source fingerprint (§3.3)."""
    headings = []
    for h in sanitized_index.get("headings", []):
        lvl = h.get("level", 0)
        txt = (h.get("text") or "").strip()
        pg = h.get("page", 0)
        if lvl and txt and pg:
            headings.append({"level": lvl, "title": txt, "page": pg, "anchor": f"p{pg}"})

    chapters = []
    for c in sanitized_index.get("chapters", []):
        title = (c.get("title") or "").strip()
        pg = c.get("page", 0)
        if title and pg:
            chapters.append({"title": title, "page": pg, "anchor": f"p{pg}"})
    chapters.sort(key=lambda e: e["page"])

    maps = []
    for m in sanitized_index.get("maps", []):
        pg = m.get("page", 0)
        if pg:
            title = (m.get("caption") or "").strip() or f"Map p.{pg}"
            maps.append({"title": title, "page": pg, "anchor": f"p{pg}"})
    maps.sort(key=lambda e: e["page"])

    figures = []
    for f in sanitized_index.get("figures", []):
        pg = f.get("page", 0)
        if pg:
            figures.append({"title": f"Figure p.{pg}", "page": pg, "anchor": f"p{pg}"})
    figures.sort(key=lambda e: e["page"])

    checks_by_p = {}
    for c in sanitized_index.get("statblock_checks", []):
        pg = c.get("page", 0)
        nm = (c.get("name") or "").strip()
        if pg and nm and pg not in checks_by_p:
            checks_by_p[pg] = nm

    statblocks_out = []
    for pg in sanitized_index.get("statblocks", []):
        if isinstance(pg, int) and pg > 0:
            title = checks_by_p.get(pg) or f"Stat block p.{pg}"
            statblocks_out.append({"title": title, "page": pg, "anchor": f"p{pg}"})
    statblocks_out.sort(key=lambda e: e["page"])

    low = sorted({int(p) for p in sanitized_index.get("low_quality_pages", []) if isinstance(p, int) and p > 0})

    return {
        "version": 1,
        "book": book_slug,
        "source": {
            "path": sanitized_index.get("book", ""),
            "content_digest": content_digest,
        },
        "headings": headings,
        "chapters": chapters,
        "maps": maps,
        "figures": figures,
        "statblocks": statblocks_out,
        "low_quality_pages": low,
    }


VALID_CATEGORIES = {"rules", "adventure"}
VALID_VISIBILITIES = {"dm_only", "player"}
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
CRED_URL_RE = re.compile(r"(?:://[^/@]+@|[?&](?:token|key|secret|sig|signature|auth|password)=)", re.I)


def build_book_manifest(
    *,
    book_id: str,
    slug: str,
    category: str,
    title: str,
    asset_version: str,
    license_str: str,
    source_pages: int,
    content_digest: str,
    book_dir: str,
    rel_files: list[str],
    images: list[dict],
    edition: str | None = None,
    book_kind: str | None = None,
    combat_coverage: dict | None = None,
) -> dict:
    """Build `book.manifest.json` v1 per §3.1 & §3.3."""
    if category not in VALID_CATEGORIES:
        raise ValueError(f"invalid category {category!r}; expected one of {sorted(VALID_CATEGORIES)}")
    if category == "rules":
        if not book_id.startswith("full-"):
            raise ValueError(f"rulebook id must follow 'full-<edition>-<kind>', got {book_id!r}")
        if not edition or not book_kind:
            raise ValueError("rulebook manifest requires both 'edition' and 'book_kind'")
    elif category == "adventure":
        if not book_id.startswith("adventure-"):
            raise ValueError(f"adventure id must follow 'adventure-<slug>', got {book_id!r}")

    files_map = {}
    for rel in sorted(rel_files):
        validate_rel_path(rel)
        full = os.path.join(book_dir, rel)
        files_map[rel] = {
            "sha256": sha256_file(full),
            "bytes": os.path.getsize(full),
        }

    # §3.2 & §3.3: files must list index/index.md, index/index.json, index/structured.json, and a .pages.md
    for req in ("index/index.md", "index/index.json", "index/structured.json"):
        if req not in files_map:
            raise ValueError(f"book manifest files missing required entry: {req}")
    if not any(k.startswith("index/") and k.endswith(".pages.md") for k in files_map):
        raise ValueError("book manifest files missing required index/<Book>.pages.md")

    # Verify every image entry has explicit visibility and every referenced path is in files_map
    normalized_images = []
    for im in images:
        entry = copy.deepcopy(im)
        vis = entry.get("visibility")
        if vis not in VALID_VISIBILITIES:
            raise ValueError(
                f"image {entry.get('id')!r} missing valid visibility (expected one of {sorted(VALID_VISIBILITIES)}, got {vis!r})"
            )
        for k in ("path", "dm_path", "player_path", "native_player_path"):
            p = entry.get(k)
            if p and p not in files_map:
                raise ValueError(f"image {entry.get('id')} references {k}={p!r} not in files")
        normalized_images.append(entry)

    manifest = {
        "schema_version": 1,
        "id": book_id,
        "slug": slug,
        "category": category,
        "title": title,
        "asset_version": asset_version,
        "license": license_str,
        "source_pages": source_pages,
        "content_digest": content_digest,
    }
    if category == "rules":
        manifest["edition"] = edition
        manifest["book_kind"] = book_kind
    elif category == "adventure":
        manifest["combat_coverage"] = combat_coverage or {"status": "none", "editions": [], "encounters": [], "gaps": []}
    manifest["files"] = files_map
    manifest["images"] = normalized_images
    return manifest


def build_assets_lock(*, catalog_version: str, bundles: list[dict], schema_version: int = 1) -> dict:
    """Build and validate `assets-lock.json` v1 per §3.1 & §3.3."""
    lock = {
        "schema_version": schema_version,
        "catalog_version": catalog_version,
        "bundles": copy.deepcopy(bundles),
    }
    errs = validate_assets_lock(lock)
    if errs:
        raise ValueError("invalid assets-lock: " + "; ".join(errs))
    return lock


def validate_assets_lock(lock: dict) -> list[str]:
    """Validate `assets-lock.json` v1 structure, uniqueness, paths, hashes, and credential safety."""
    errors = []
    if lock.get("schema_version") != 1:
        errors.append(f"unsupported schema_version: {lock.get('schema_version')!r}")
    if not isinstance(lock.get("catalog_version"), str) or not lock["catalog_version"].strip():
        errors.append("missing non-empty catalog_version")
    bundles = lock.get("bundles")
    if not isinstance(bundles, list) or not bundles:
        errors.append("bundles must be a non-empty array")
        return errors

    seen_bundle_ids = set()
    seen_book_ids = set()
    seen_manifest_paths = set()
    seen_pack_ids = set()
    seen_pack_paths = set()

    for b in bundles:
        bid = b.get("id")
        if not isinstance(bid, str) or not bid.strip():
            errors.append("bundle missing id")
            continue
        if bid in seen_bundle_ids:
            errors.append(f"duplicate bundle id: {bid}")
        seen_bundle_ids.add(bid)

        for req_str in ("version", "min_cli_version", "format", "url"):
            if not isinstance(b.get(req_str), str) or not b[req_str].strip():
                errors.append(f"bundle {bid} missing {req_str}")
        if b.get("format") not in ("zip",):
            errors.append(f"bundle {bid} invalid format: {b.get('format')!r}")
        if isinstance(b.get("url"), str) and CRED_URL_RE.search(b["url"]):
            errors.append(f"bundle {bid} url must not contain credentials")
        if not isinstance(b.get("bytes"), int) or b["bytes"] <= 0:
            errors.append(f"bundle {bid} bytes must be positive int")
        if not isinstance(b.get("unpacked_bytes"), int) or b["unpacked_bytes"] <= 0:
            errors.append(f"bundle {bid} unpacked_bytes must be positive int")
        if not isinstance(b.get("sha256"), str) or not SHA256_RE.match(b["sha256"]):
            errors.append(f"bundle {bid} invalid sha256")

        books = b.get("books")
        if not isinstance(books, list) or not books:
            errors.append(f"bundle {bid} books must be a non-empty array")
            continue
        for bk in books:
            bk_id = bk.get("id")
            if not isinstance(bk_id, str) or not bk_id.strip():
                errors.append(f"bundle {bid} has book missing id")
                continue
            if bk_id in seen_book_ids:
                errors.append(f"duplicate book id: {bk_id}")
            seen_book_ids.add(bk_id)

            if not isinstance(bk.get("asset_version"), str) or not bk["asset_version"].strip():
                errors.append(f"book {bk_id} missing asset_version")
            mpath = bk.get("manifest_path")
            try:
                validate_rel_path(mpath)
            except ValueError as e:
                errors.append(f"book {bk_id} invalid manifest_path: {e}")
            else:
                if mpath in seen_manifest_paths:
                    errors.append(f"duplicate manifest_path: {mpath}")
                seen_manifest_paths.add(mpath)
            if not isinstance(bk.get("manifest_sha256"), str) or not SHA256_RE.match(bk["manifest_sha256"]):
                errors.append(f"book {bk_id} invalid manifest_sha256")

            if bk_id.startswith("full-"):
                pid = bk.get("pack_id")
                ppath = bk.get("pack_path")
                if not isinstance(pid, str) or pid != bk_id:
                    errors.append(f"rulebook {bk_id} pack_id must equal book id, got {pid!r}")
                elif pid in seen_pack_ids:
                    errors.append(f"duplicate pack_id: {pid}")
                else:
                    seen_pack_ids.add(pid)
                try:
                    validate_rel_path(ppath)
                except ValueError as e:
                    errors.append(f"rulebook {bk_id} invalid pack_path: {e}")
                else:
                    if ppath in seen_pack_paths:
                        errors.append(f"duplicate pack_path: {ppath}")
                    seen_pack_paths.add(ppath)
                if not isinstance(bk.get("pack_sha256"), str) or not SHA256_RE.match(bk["pack_sha256"]):
                    errors.append(f"rulebook {bk_id} invalid pack_sha256")
                if not isinstance(bk.get("pack_bytes"), int) or bk["pack_bytes"] <= 0:
                    errors.append(f"rulebook {bk_id} pack_bytes must be positive int")
            elif bk_id.startswith("adventure-"):
                for forbidden in ("pack_id", "pack_path", "pack_sha256", "pack_bytes"):
                    if forbidden in bk:
                        errors.append(f"adventure {bk_id} must not declare {forbidden}")
            else:
                errors.append(f"book id {bk_id!r} must start with 'full-' or 'adventure-'")
    return errors


def is_forbidden_rel_path(rel_path: str) -> bool:
    parts = rel_path.replace("\\", "/").split("/")
    base = parts[-1]
    if base.lower().endswith(".pdf"):
        return True
    if base in FORBIDDEN_EXACT:
        return True
    if any(seg in FORBIDDEN_DIRS for seg in parts[:-1]):
        return True
    return False


def package_zip_whitelist(stage_root: str, out_zip: str, rel_paths: list[str]) -> dict:
    """Create a deterministic ZIP archive containing ONLY whitelisted files."""
    sorted_paths = sorted(set(rel_paths))
    for rel in sorted_paths:
        validate_rel_path(rel)
        if is_forbidden_rel_path(rel):
            raise ValueError(f"forbidden file in archive whitelist: {rel}")
    os.makedirs(os.path.dirname(out_zip) or ".", exist_ok=True)
    unpacked_bytes = 0
    with zipfile.ZipFile(out_zip, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as zf:
        for rel in sorted_paths:
            full = os.path.join(stage_root, rel)
            data = open(full, "rb").read()
            unpacked_bytes += len(data)
            zi = zipfile.ZipInfo(rel, date_time=(2026, 12, 23, 0, 0, 0))
            zi.compress_type = zipfile.ZIP_DEFLATED
            zf.writestr(zi, data)
    return {
        "path": out_zip,
        "bytes": os.path.getsize(out_zip),
        "unpacked_bytes": unpacked_bytes,
        "sha256": sha256_file(out_zip),
        "file_count": len(sorted_paths),
    }


def verify_zip_archive(zip_path: str, expected_sha256: str | None = None) -> dict:
    """Verify ZIP integrity, whitelist cleanliness, no path traversal, and optional sha256."""
    actual_sha = sha256_file(zip_path)
    errors = []
    if expected_sha256 and actual_sha != expected_sha256:
        errors.append(f"sha256 mismatch: {actual_sha} != {expected_sha256}")
    names = []
    unpacked = 0
    with zipfile.ZipFile(zip_path, "r") as zf:
        bad = zf.testzip()
        if bad is not None:
            errors.append(f"corrupt zip member: {bad}")
        for info in zf.infolist():
            names.append(info.filename)
            unpacked += info.file_size
            try:
                validate_rel_path(info.filename)
            except ValueError as err:
                errors.append(str(err))
            if is_forbidden_rel_path(info.filename):
                errors.append(f"forbidden file in zip: {info.filename}")
    return {
        "ok": not errors,
        "errors": errors,
        "sha256": actual_sha,
        "bytes": os.path.getsize(zip_path),
        "unpacked_bytes": unpacked,
        "file_count": len(names),
    }
