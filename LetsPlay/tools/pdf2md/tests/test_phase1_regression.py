"""Phase 1 regression tests: statblocks, audit small-caps, composite figures, release gate, and packager."""

import hashlib
import os

import pymupdf
import pytest
from PIL import Image

from pdf2md import audit, figures, fixes, release_pack, repair, review, statblocks as sb
from pdf2md.convert import Book


# ----------------------------------------------------------------- statblocks
def test_statblock_bold_and_tight_triples():
    md = """<a id="p349"></a>
### Ape
*Medium Beast, Unaligned*
**AC** 12 **Initiative** +2 (12)
**HP** 19 (3d8 + 6)
**Speed** 30 ft., Climb 30 ft.

| **STR** | 16 | +3 | +3 | **DEX** | 14 | +2 | +2 | **CON** | 14 | +2 | +2 |
| **INT** | 6 | −2 | −2 | **WIS** | 12 | +1 | +1 | **CHA** | 7 | −2 | −2 |

**CR** 1/2 (XP 100; PB +2)
"""
    b = sb.parse(md)
    assert b["ac"] == 12 and b["hp"] == 19 and b["cr"] == "1/2"
    assert b["abilities_by_name"]["con"] == (14, 2)
    assert sb.check(b) == ("ok", [])

    tight = md.replace("| **STR** | 16", "| **Str**16").replace("| **CON** | 14", "| **Con**14")
    b2 = sb.parse(tight)
    assert b2["abilities_by_name"]["str"] == (16, 3)
    assert b2["abilities_by_name"]["con"] == (14, 2)
    assert sb.check(b2) == ("ok", [])


def test_statblock_label_bound_con_no_positional_bug():
    # Even if DEX is missing/unreadable and INT appears 3rd, CON must be bound by label, not ab[2]
    md = """<a id="p10"></a>
### Test Beast
**AC** 13
**HP** 22 (4d8 + 4)
**STR** 14 +2 +2  **INT** 6 -2 -2  **CON** 12 +1 +1  **WIS** 10 +0 +0  **CHA** 8 -1 -1
**CR** 1/2 (XP 100; PB +2)
"""
    b = sb.parse(md)
    assert b["abilities_by_name"]["con"] == (12, 1)
    status, issues = sb.check(b)
    # DEX is missing -> DEX unreadable, but NO bogus HP bonus error from INT (-2)!
    assert status == "fail"
    assert any("DEX unreadable" in i for i in issues)
    assert not any("HP bonus" in i for i in issues)


def test_statblock_loosened_start_and_table_and_hp_fallback():
    md = """<a id="p23"></a>
### AZER
Armo.r Class 17 (natural armor, shield)
Hit Points 39 (6d8 + 12)
Speed 30 ft.
| STR 17 (+3) | DEX 12 (+1) | CON 15 (+2) | INT 12 (+1) | WIS 13 (+1) | CHA 10 (+0) |
**Challenge** 2 (450 XP)

<a id="p63"></a>
#### LARVA
|Armor Class 9|||||
|---|---|---|---|---|
|Hit Points 9 (2d8)|||||
|STR|DEX|CON|INT|WIS|CHA|
|9 (-1)|9 (-1)|10 (+0)|6 (-2)|10 (+0)|2 (-4)|
**Challenge** 0 (10 XP)

<a id="p99"></a>
### GHOSTLY GUARD
Armor ???
Hit Points 22 (4d8 + 4)
Speed 30 ft.
**STR** 12 +1 +1 **DEX** 12 +1 +1 **CON** 12 +1 +1 **INT** 10 +0 +0 **WIS** 10 +0 +0 **CHA** 10 +0 +0
**CR** 1/2 (XP 100; PB +2)
"""
    _, res = sb.annotate(md)
    assert len(res) == 3
    assert [r["page"] for r in res] == [23, 63, 99]
    assert res[0]["status"] == "ok" and res[0]["name"] == "Azer"
    assert res[1]["status"] == "ok" and res[1]["name"] == "Larva"
    assert res[2]["status"] == "incomplete" and res[2]["name"] == "Ghostly Guard"


def test_statblock_name_before_no_cross_column_bleed():
    md = """<a id="p12"></a>
### DRAGON
**Armor Class** 18
**Hit Points** 100 (10d10 + 45)
**Challenge** 5 (1,800 XP)

### ACTIONS
Bite attack text here.

**Armor Class** 12
**Hit Points** 9 (2d8)
**STR** 10 +0 +0 **DEX** 10 +0 +0 **CON** 10 +0 +0 **INT** 10 +0 +0 **WIS** 10 +0 +0 **CHA** 10 +0 +0
**CR** 0 (XP 10; PB +2)
"""
    _, res = sb.annotate(md)
    assert len(res) == 2
    assert res[0]["name"] == "Dragon"
    # Second block has no heading after ACTIONS barrier; must NOT steal "Dragon" or "Actions"
    assert res[1]["name"] == ""


# ----------------------------------------------------------------- audit small-caps
def test_audit_small_caps_normalization():
    raw = "B u i l d i n g B r u e n o r\nl e v e l\nC u s t o m i z i n g A b i l i t y S c o r e s"
    norm = audit.normalize_ref(raw)
    assert "Building Bruenor" in norm
    assert "level" in norm
    assert "Customizing Ability Scores" in norm


# ----------------------------------------------------------------- figures composite
def test_figures_digital_native_two_fullpage_layers(tmp_path):
    """2014 PHB-style page: 2 full-page images + normal visible text -> composite extraction."""
    pdf = str(tmp_path / "Digital2014.pdf")
    src = pymupdf.open()
    pg = src.new_page(width=612, height=792)
    pg.draw_oval(pymupdf.Rect(150, 230, 460, 520), color=(0, 0, 0), fill=(0.25, 0.1, 0.1))
    pix = pg.get_pixmap(dpi=150)

    doc = pymupdf.open()
    out = doc.new_page(width=612, height=792)
    # Two full-page image layers (mimics 2014 PHB parchment + art layer)
    out.insert_image(out.rect, stream=pix.tobytes("png"))
    out.insert_image(out.rect, stream=pix.tobytes("png"))
    y = 60
    for i in range(12):
        out.insert_text((50, y), f"Normal visible text line {i} describing a core rule in the handbook.", fontsize=10)
        y += 13
    y = 580
    for i in range(6):
        out.insert_text((50, y), f"Additional paragraph below the illustration, line {i} of text.", fontsize=10)
        y += 13
    doc.save(pdf)

    d = pymupdf.open(pdf)
    assert figures.has_fullpage_bg(d[0])
    assert figures.needs_composite_extraction(d[0])
    d.close()

    b = Book(pdf, chunk_size=10)
    b.convert_chunk(0, 1)
    md = b.assemble()
    b.close()
    info = b.m["pages"]["1"]
    assert "scan" in info["flags"]
    assert len(info.get("art", [])) == 1
    assert "img/p0001-a1.webp" in md


# ----------------------------------------------------------------- release gate & fixes
def test_release_gate_strict_rejects_and_quarantines(tmp_path):
    before = {"recall": 0.96, "unknown_1k": 10.0, "words": 200, "badness": 5.0,
              "table_issues": 0, "sus_heads": 0, "interleaved": 0, "stutter": False,
              "check_pdf": 0, "inferred": 0}
    # 1. Recall drop rejected even if unknown_1k improved
    after_drop = dict(before, recall=0.94, unknown_1k=5.0)
    ok, reasons = review.judge(before, after_drop, strict=True)
    assert not ok and any("recall dropped" in r for r in reasons)

    # 2. Missing reference rejected without visual_verified override
    before_none = dict(before, recall=None)
    after_none = dict(before, recall=None)
    ok, reasons = review.judge(before_none, after_none, strict=True)
    assert not ok and any("reference layer unavailable" in r for r in reasons)
    ok2, _ = review.judge(before_none, after_none, strict=True,
                          ocr_ref_override={"visual_verified": True, "reason": "checked 170dpi"})
    assert ok2

    # 3. Residual check_pdf / inferred rejected
    ok, reasons = review.judge(before, dict(before, check_pdf=1), strict=True)
    assert not ok and any("check_pdf" in r for r in reasons)
    ok, reasons = review.judge(before, dict(before, inferred=1), strict=True)
    assert not ok and any("inferred" in r for r in reasons)

    # 4. Quarantine never overwrites valid fix
    bdir = str(tmp_path)
    sha = "a" * 64
    old_md = '<a id="p1"></a>\n![art](img/p0001-a1.webp)\nHello world.'
    good_md = '<a id="p1"></a>\n![art](img/p0001-a1.webp)\nHello world corrected.'
    rec1 = review.apply_release_candidate(bdir, 1, sha, before, before, old_md, good_md, evidence="ok")
    assert rec1["status"] == "accepted"
    valid, errs = fixes.validate_release_fixes(bdir, sha)
    assert not errs and 1 in valid

    bad_md = '<a id="p1"></a>\nShort.'
    rec2 = review.apply_release_candidate(bdir, 1, sha, before, dict(before, words=10), old_md, bad_md)
    assert rec2["status"] == "rejected"
    assert os.path.isfile(os.path.join(bdir, "fixes", "rejected", "p0001.md"))
    # Original accepted fix is untouched
    valid2, errs2 = fixes.validate_release_fixes(bdir, sha)
    assert not errs2 and "Hello world corrected." in valid2[1]

    # 5. Plain manual fix without mode=release is rejected by validate_release_fixes
    fixes.write_fix(os.path.join(bdir, "fixes", "p0002.md"), sha, "0.6.0", "manual", '<a id="p2"></a>\nHi')
    _, errs3 = fixes.validate_release_fixes(bdir, sha)
    assert any("p.2" in e and "release gate" in e for e in errs3)


# ----------------------------------------------------------------- release_pack
def test_release_pack_sanitize_digest_consistency_and_zip(tmp_path):
    idx = {
        "pdf": "Secret Book.pdf",
        "book": "Secret Book.pages.md",
        "page_count": 2,
        "headings": [{"level": 1, "text": "Intro", "page": 1}],
        "chapters": [{"title": "Intro", "page": 1}],
        "statblock_checks": [{"page": 2, "name": "Lion", "status": "fail", "issues": ["INT 3"]}],
        "local_leak": "/Users/someone/foo.pdf",
    }
    clean = release_pack.sanitize_index_json(idx)
    assert "pdf" not in clean and "local_leak" not in clean

    md_bytes = b'<a id="p1"></a>\nHello\n<a id="p2"></a>\n![img](img/p0002.webp)\nWorld\n'
    idx_bytes = b'{"book":"Book.pages.md"}'
    d1 = release_pack.compute_content_digest("index/Book.pages.md", md_bytes, "index/index.json", idx_bytes)
    expected_payload = (
        f"index/Book.pages.md\x00{hashlib.sha256(md_bytes).hexdigest()}\n"
        f"index/index.json\x00{hashlib.sha256(idx_bytes).hexdigest()}\n"
    ).encode("utf-8")
    assert d1 == hashlib.sha256(expected_payload).hexdigest()

    # Consistency check
    idx_dir = tmp_path / "index"
    (idx_dir / "img").mkdir(parents=True)
    Image.new("RGB", (64, 64), (10, 20, 30)).save(idx_dir / "img" / "p0002.webp", "WEBP")
    c_fail = release_pack.check_book_consistency(md_bytes.decode(), 2, str(idx_dir), clean, dispositions={})
    assert not c_fail["ok"] and c_fail["statblock_unresolved"] == 1
    c_ok = release_pack.check_book_consistency(
        md_bytes.decode(), 2, str(idx_dir), clean,
        dispositions={"p2:Lion": {"category": "c_book_errata", "note": "printed errata"}},
    )
    assert c_ok["ok"] and c_ok["statblock_unresolved"] == 0 and c_ok["statblock_warnings_original"] == 1

    # Whitelist ZIP rejects forbidden files
    (tmp_path / "audit.json").write_text("{}")
    with pytest.raises(ValueError):
        release_pack.package_zip_whitelist(str(tmp_path), str(tmp_path / "bad.zip"), ["audit.json"])
    (idx_dir / "index.json").write_bytes(idx_bytes)
    out = release_pack.package_zip_whitelist(str(tmp_path), str(tmp_path / "ok.zip"), ["index/index.json", "index/img/p0002.webp"])
    v = release_pack.verify_zip_archive(out["path"], out["sha256"])
    assert v["ok"] and v["file_count"] == 2


def test_has_stutter_ignores_markdown_table_delimiters():
    from pdf2md import fallback
    table = (
        "| | | MOD | SAVE | | | MOD | SAVE | | | MOD | SAVE |\n"
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |\n"
        "| **Str** | 16 | +3 | +3 | **Dex** | 14 | +2 | +2 | **Con** | 14 | +2 | +2 |\n"
    )
    assert not fallback.has_stutter(table)
    assert fallback.has_stutter("the quick brown fox " * 5)


def test_book_manifest_and_assets_lock_schema_v1(tmp_path):
    """§3.1 & §3.3 schema contract: rules category, full- IDs, index.md, image visibility, bundles[] array."""
    bdir = tmp_path / "book"
    idx = bdir / "index"
    img = idx / "img"
    img.mkdir(parents=True)
    (idx / "Book.pages.md").write_text('<a id="p1"></a>\nHi\n', encoding="utf-8")
    (idx / "index.md").write_text("# Index\n", encoding="utf-8")
    (idx / "index.json").write_text('{"book":"Book.pages.md"}\n', encoding="utf-8")
    (idx / "structured.json").write_text('{"version":1}\n', encoding="utf-8")
    Image.new("RGB", (32, 32), (10, 20, 30)).save(img / "p0001.webp", "WEBP")
    Image.new("RGB", (32, 32), (30, 20, 10)).save(img / "p0001-player.webp", "WEBP")

    rel_files = [
        "index/Book.pages.md",
        "index/index.md",
        "index/index.json",
        "index/structured.json",
        "index/img/p0001.webp",
        "index/img/p0001-player.webp",
    ]
    digest = "0" * 64
    valid_imgs = [
        {
            "id": "p0001", "page": 1, "tier": "A", "kind": "map_dm",
            "path": "index/img/p0001.webp", "dm_path": "index/img/p0001.webp",
            "player_path": "index/img/p0001-player.webp", "visibility": "dm_only",
            "width": 32, "height": 32, "bytes": 100,
        },
        {
            "id": "p0001-player", "page": 1, "tier": "A", "kind": "map_player_tactical",
            "path": "index/img/p0001-player.webp", "dm_path": "index/img/p0001.webp",
            "player_path": "index/img/p0001-player.webp", "visibility": "player",
            "width": 32, "height": 32, "bytes": 100,
        },
    ]

    # Rejects legacy category="rule" and id="rule-..."
    with pytest.raises(ValueError, match="invalid category"):
        release_pack.build_book_manifest(
            book_id="full-2014-phb", slug="2014-phb", category="rule", title="PHB",
            asset_version="1.0", license_str="licensed", source_pages=1, content_digest=digest,
            book_dir=str(bdir), rel_files=rel_files, images=valid_imgs, edition="2014", book_kind="phb",
        )
    with pytest.raises(ValueError, match="full-<edition>-<kind>"):
        release_pack.build_book_manifest(
            book_id="rule-2014-phb", slug="2014-phb", category="rules", title="PHB",
            asset_version="1.0", license_str="licensed", source_pages=1, content_digest=digest,
            book_dir=str(bdir), rel_files=rel_files, images=valid_imgs, edition="2014", book_kind="phb",
        )
    # Rejects missing index/index.md
    with pytest.raises(ValueError, match="index/index.md"):
        release_pack.build_book_manifest(
            book_id="full-2014-phb", slug="2014-phb", category="rules", title="PHB",
            asset_version="1.0", license_str="licensed", source_pages=1, content_digest=digest,
            book_dir=str(bdir), rel_files=[r for r in rel_files if r != "index/index.md"],
            images=valid_imgs, edition="2014", book_kind="phb",
        )
    # Rejects image missing visibility
    bad_img = dict(valid_imgs[0])
    del bad_img["visibility"]
    with pytest.raises(ValueError, match="visibility"):
        release_pack.build_book_manifest(
            book_id="full-2014-phb", slug="2014-phb", category="rules", title="PHB",
            asset_version="1.0", license_str="licensed", source_pages=1, content_digest=digest,
            book_dir=str(bdir), rel_files=rel_files, images=[bad_img], edition="2014", book_kind="phb",
        )

    # Valid rulebook manifest
    bm = release_pack.build_book_manifest(
        book_id="full-2014-phb", slug="2014-phb", category="rules", title="PHB",
        asset_version="2026.12.23-pilot.1", license_str="licensed-bundled", source_pages=1,
        content_digest=digest, book_dir=str(bdir), rel_files=rel_files,
        images=valid_imgs, edition="2014", book_kind="phb",
    )
    assert bm["category"] == "rules"
    assert bm["id"] == "full-2014-phb"
    assert "index/index.md" in bm["files"]
    assert all(im["visibility"] in ("dm_only", "player") for im in bm["images"])

    # Valid assets-lock v1 (§3.3)
    h = "a" * 64
    lock = release_pack.build_assets_lock(
        catalog_version="2026.12.23-pilot.1",
        bundles=[
            {
                "id": "core",
                "version": "2026.12.23-pilot.1",
                "min_cli_version": "1.27.0",
                "format": "zip",
                "url": "https://example.invalid/assets/core.zip",
                "bytes": 1024,
                "unpacked_bytes": 2048,
                "sha256": h,
                "books": [
                    {
                        "id": "full-2014-phb",
                        "asset_version": "2026.12.23-pilot.1",
                        "manifest_path": "Rules/2014/2014-players-handbook/book.manifest.json",
                        "manifest_sha256": h,
                        "pack_id": "full-2014-phb",
                        "pack_path": "Rules/packs/full-2014-phb.pack.json",
                        "pack_sha256": h,
                        "pack_bytes": 512,
                    }
                ],
            },
            {
                "id": "adventure-keys-from-the-golden-vault",
                "version": "2026.12.23-pilot.1",
                "min_cli_version": "1.27.0",
                "format": "zip",
                "url": "https://example.invalid/assets/kftgv.zip",
                "bytes": 512,
                "unpacked_bytes": 1024,
                "sha256": h,
                "books": [
                    {
                        "id": "adventure-keys-from-the-golden-vault",
                        "asset_version": "2026.12.23-pilot.1",
                        "manifest_path": "Adventures/keys-from-the-golden-vault/book.manifest.json",
                        "manifest_sha256": h,
                    }
                ],
            },
        ],
    )
    assert lock["schema_version"] == 1
    assert isinstance(lock["bundles"], list) and len(lock["bundles"]) == 2
    assert release_pack.validate_assets_lock(lock) == []

    # Reject credentials in URL
    bad_lock = dict(lock, bundles=[dict(lock["bundles"][0], url="https://user:pass@example.invalid/core.zip")])
    assert any("credentials" in e for e in release_pack.validate_assets_lock(bad_lock))


def test_statblock_bolded_pairs_and_long_table_cr():
    """Bolded 2014 ability pairs and Challenge lines beyond 40 lines (after multi-row tables)."""
    spacer = "\n".join(["| col1 | col2 |" for _ in range(38)])
    md = f"""<a id="p147"></a>
### MARID
**Armor Class** 17 (natural armor)
**Hit Points** 229 (17d12 + 119)
**Speed** 30 ft., fly 60 ft., swim 90 ft.
**STR DEX CON INT WIS CHA** 22 (+6) 12 **(+1)** 24 (+7) 18 (+4) 17 (+3) 18 (+4)
{spacer}
**Challenge** 11 (7,200 XP)
"""
    _, res = sb.annotate(md)
    assert len(res) == 1
    assert res[0]["name"] == "Marid"
    assert res[0]["status"] == "ok", res[0]

