#!/usr/bin/env python3
"""Replayable stdlib-only validator for bundled-assets-v2 JSON Schema & synthetic fixtures.

Verifies:
  1. Appendix A in docs/IMAGE-DIGITIZATION-V2-PLAN.md matches docs/schemas/bundled-assets-v2.schema.json.
  2. Strict JSON parsing (rejects top-level and nested duplicate keys).
  3. JSON Schema Draft 2020-12 structural constraints (incl. prefixItems, propertyNames, allOf/if/then/else).
  4. Semantic assertions (map-25d geometry & anti-spoiler invariants, topology endpoints, handout text digest/ranges, manifest bijection).
  5. Cross-file bundle consistency for synth-rules-2024 (exact file sizes, SHA-256, external refs, §2.3 input_sha256/output_sha256).
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import sys
from pathlib import Path


def parse_no_dups(raw: str):
    def hook(pairs):
        obj = {}
        for k, v in pairs:
            if k in obj:
                raise ValueError(f"Duplicate JSON key: {k!r}")
            obj[k] = v
        return obj

    return json.loads(raw, object_pairs_hook=hook)


def is_int(v) -> bool:
    return isinstance(v, int) and not isinstance(v, bool)


def resolve_ref(root: dict, ref: str):
    if not ref.startswith("#/"):
        raise ValueError(f"Unsupported $ref: {ref}")
    cur = root
    for part in ref[2:].split("/"):
        cur = cur[part]
    return cur


def validate_schema(val, schema, root: dict, path: str = "$") -> list[str]:
    errors: list[str] = []
    if schema is True:
        return errors
    if schema is False:
        return [f"{path}: disallowed by false schema"]

    if "$ref" in schema:
        target = resolve_ref(root, schema["$ref"])
        errors.extend(validate_schema(val, target, root, path))

    if "const" in schema:
        c = schema["const"]
        if type(val) is not type(c) or val != c:
            errors.append(f"{path}: expected const {c!r}, got {val!r}")

    if "enum" in schema:
        if not any(type(val) is type(e) and val == e for e in schema["enum"]):
            errors.append(f"{path}: {val!r} not in enum {schema['enum']!r}")

    if "type" in schema:
        t = schema["type"]
        ok = (
            (t == "object" and isinstance(val, dict))
            or (t == "array" and isinstance(val, list))
            or (t == "string" and isinstance(val, str))
            or (t == "integer" and is_int(val))
            or (t == "boolean" and isinstance(val, bool))
            or (t == "null" and val is None)
        )
        if not ok:
            errors.append(f"{path}: expected type {t}, got {type(val).__name__}")
            return errors

    if isinstance(val, str):
        if "minLength" in schema and len(val) < schema["minLength"]:
            errors.append(f"{path}: len {len(val)} < minLength {schema['minLength']}")
        if "maxLength" in schema and len(val) > schema["maxLength"]:
            errors.append(f"{path}: len {len(val)} > maxLength {schema['maxLength']}")
        if "pattern" in schema and re.search(schema["pattern"], val) is None:
            errors.append(f"{path}: {val!r} does not match pattern {schema['pattern']!r}")

    if is_int(val):
        if "minimum" in schema and val < schema["minimum"]:
            errors.append(f"{path}: {val} < minimum {schema['minimum']}")
        if "maximum" in schema and val > schema["maximum"]:
            errors.append(f"{path}: {val} > maximum {schema['maximum']}")

    if isinstance(val, list):
        if "minItems" in schema and len(val) < schema["minItems"]:
            errors.append(f"{path}: len {len(val)} < minItems {schema['minItems']}")
        if "maxItems" in schema and len(val) > schema["maxItems"]:
            errors.append(f"{path}: len {len(val)} > maxItems {schema['maxItems']}")
        if schema.get("uniqueItems"):
            seen = set()
            for item in val:
                key = json.dumps(item, sort_keys=True)
                if key in seen:
                    errors.append(f"{path}: duplicate array item {item!r}")
                seen.add(key)
        prefix = schema.get("prefixItems")
        if prefix is not None:
            for i, sub in enumerate(prefix):
                if i < len(val):
                    errors.extend(validate_schema(val[i], sub, root, f"{path}[{i}]"))
            if "items" in schema:
                for i in range(len(prefix), len(val)):
                    errors.extend(validate_schema(val[i], schema["items"], root, f"{path}[{i}]"))
        elif "items" in schema:
            for i, item in enumerate(val):
                errors.extend(validate_schema(item, schema["items"], root, f"{path}[{i}]"))

    if isinstance(val, dict):
        if "minProperties" in schema and len(val) < schema["minProperties"]:
            errors.append(f"{path}: props {len(val)} < minProperties {schema['minProperties']}")
        if "maxProperties" in schema and len(val) > schema["maxProperties"]:
            errors.append(f"{path}: props {len(val)} > maxProperties {schema['maxProperties']}")
        for req in schema.get("required", []):
            if req not in val:
                errors.append(f"{path}: missing required property {req!r}")
        if "propertyNames" in schema:
            for k in val.keys():
                errors.extend(validate_schema(k, schema["propertyNames"], root, f"{path}.<key:{k}>"))
        props = schema.get("properties", {})
        add_props = schema.get("additionalProperties", True)
        for k, v in val.items():
            if k in props:
                errors.extend(validate_schema(v, props[k], root, f"{path}.{k}"))
            elif add_props is False:
                errors.append(f"{path}: additional property {k!r} not allowed")
            elif isinstance(add_props, dict):
                errors.extend(validate_schema(v, add_props, root, f"{path}.{k}"))

    if "allOf" in schema:
        for sub in schema["allOf"]:
            errors.extend(validate_schema(val, sub, root, path))

    if "anyOf" in schema:
        if not any(len(validate_schema(val, sub, root, path)) == 0 for sub in schema["anyOf"]):
            errors.append(f"{path}: failed anyOf")

    if "oneOf" in schema:
        matches = sum(1 for sub in schema["oneOf"] if len(validate_schema(val, sub, root, path)) == 0)
        if matches != 1:
            errors.append(f"{path}: expected exactly 1 oneOf match, got {matches}")

    if "not" in schema:
        if len(validate_schema(val, schema["not"], root, path)) == 0:
            errors.append(f"{path}: matched forbidden 'not' subschema")

    if "if" in schema:
        cond_ok = len(validate_schema(val, schema["if"], root, path)) == 0
        if cond_ok and "then" in schema:
            errors.extend(validate_schema(val, schema["then"], root, path))
        elif (not cond_ok) and "else" in schema:
            errors.extend(validate_schema(val, schema["else"], root, path))

    return errors


def point_on_segment(p, a, b) -> bool:
    cross = (p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])
    if cross != 0:
        return False
    return min(a[0], b[0]) <= p[0] <= max(a[0], b[0]) and min(a[1], b[1]) <= p[1] <= max(a[1], b[1])


def validate_semantics(val: dict, branch: str) -> list[str]:
    errors: list[str] = []
    if branch == "topology":
        node_ids = {n["id"] for n in val["nodes"]}
        if len(node_ids) != len(val["nodes"]):
            errors.append("Duplicate topology node id")
        for e in val["edges"]:
            if e["from"] not in node_ids:
                errors.append(f"Edge {e['id']}: dangling 'from' node {e['from']!r}")
            if e["to"] not in node_ids:
                errors.append(f"Edge {e['id']}: dangling 'to' node {e['to']!r}")
    elif branch == "text":
        lines = val["verbatim_text"]
        if val["line_count"] != len(lines):
            errors.append(f"line_count {val['line_count']} != len(verbatim_text) {len(lines)}")
        joined = "\n".join(lines) + ("\n" if val["final_lf"] else "")
        digest = hashlib.sha256(joined.encode("utf-8")).hexdigest()
        if val["text_sha256"] != digest:
            errors.append(f"text_sha256 mismatch: expected {digest}, got {val['text_sha256']}")
        for m in val["dm_clue_mapping"]:
            if not (1 <= m["first"] <= m["last"] <= val["line_count"]):
                errors.append(f"Invalid dm_clue_mapping range {m}")
    elif branch == "map":
        level_rooms: dict[str, dict[str, dict]] = {}
        for lvl in val["levels"]:
            rooms_by_id = {r["id"]: r for r in lvl["rooms"]}
            if len(rooms_by_id) != len(lvl["rooms"]):
                errors.append(f"Level {lvl['id']}: duplicate room id")
            level_rooms[lvl["id"]] = rooms_by_id
            walls = {w["id"]: w for w in lvl["walls"]}
            # Anti-spoiler check: public walls must not extend beyond public room bounding boxes
            pub_rooms = [r for r in lvl["rooms"] if not r["secret"]]
            if pub_rooms and not lvl["secret"]:
                pub_xs = [pt[0] for r in pub_rooms for pt in r["polygon"]]
                pub_ys = [pt[1] for r in pub_rooms for pt in r["polygon"]]
                min_x, max_x = min(pub_xs), max(pub_xs)
                min_y, max_y = min(pub_ys), max(pub_ys)
                for w in lvl["walls"]:
                    if not w["secret"]:
                        for pt in (w["from"], w["to"]):
                            if not (min_x <= pt[0] <= max_x and min_y <= pt[1] <= max_y):
                                errors.append(
                                    f"Level {lvl['id']} public wall {w['id']} endpoint {pt} extends outside public room bounds [{min_x},{max_x}]x[{min_y},{max_y}]"
                                )
            for p in lvl["portals"]:
                w = walls.get(p["wall_id"])
                if w is None:
                    errors.append(f"Portal {p['id']}: unknown wall_id {p['wall_id']!r}")
                else:
                    if not (
                        point_on_segment(p["from"], w["from"], w["to"])
                        and point_on_segment(p["to"], w["from"], w["to"])
                    ):
                        errors.append(f"Portal {p['id']} not collinear/contained on wall {p['wall_id']}")
                for r in p["rooms"]:
                    if r != "outside" and r not in rooms_by_id:
                        errors.append(f"Portal {p['id']}: unknown room {r!r}")
                    elif r != "outside" and (not p["secret"]) and rooms_by_id[r]["secret"]:
                        errors.append(f"Portal {p['id']}: public portal connects to secret room {r!r}")
        for lnk in val["links"]:
            for side in ("from", "to"):
                ep = lnk[side]
                if ep["level"] not in level_rooms or ep["room"] not in level_rooms[ep["level"]]:
                    errors.append(f"Link {lnk['id']}.{side}: unknown level/room {ep}")
    elif branch == "manifest":
        img_by_id = {img["id"]: img for img in val["images"]}
        if len(img_by_id) != len(val["images"]):
            errors.append("Duplicate image id")
        asset_img_ids = set()
        for a in val["assets"]:
            for iid in a["image_ids"]:
                asset_img_ids.add(iid)
                if iid not in img_by_id:
                    errors.append(f"Asset {a['id']}: unknown image_id {iid!r}")
                elif img_by_id[iid]["asset_id"] != a["id"]:
                    errors.append(f"Image {iid!r} asset_id mismatch")
            if a["path"] not in val["files"]:
                errors.append(f"Asset {a['id']}: path {a['path']!r} not in files")
            if a["player"] is not None and a["player"]["format"] == "webp":
                pid = a["player"]["image_id"]
                if pid not in img_by_id or img_by_id[pid]["visibility"] != "player":
                    errors.append(f"Asset {a['id']}: webp permit image_id {pid!r} must reference a player image")
        if set(img_by_id.keys()) != asset_img_ids:
            errors.append(f"images[] IDs {set(img_by_id.keys())} != assets[].image_ids {asset_img_ids}")
        for img in val["images"]:
            if img["path"] not in val["files"]:
                errors.append(f"Image {img['id']}: path {img['path']!r} not in files")
    return errors


def frame(s: str) -> bytes:
    b = s.encode("utf-8")
    return f"{len(b)}:".encode("ascii") + b


def compute_input_sha256(book_id, asset_version, asset_id, permit, files_map, input_paths) -> str:
    h = hashlib.sha256()
    for part in [
        "talkdnd-player-1",
        book_id,
        asset_version,
        asset_id,
        permit["id"],
        permit["format"],
        permit["renderer"],
        "" if permit["image_id"] is None else permit["image_id"],
    ]:
        h.update(frame(part))
    for p in sorted(set(input_paths)):
        h.update(frame(p))
        h.update(frame(files_map[p]["sha256"]))
    return h.hexdigest()


def validate_bundle(bundle_cfg: dict, fixtures_dir: Path) -> list[str]:
    errors: list[str] = []
    manifest = parse_no_dups((fixtures_dir / bundle_cfg["manifest"]).read_text(encoding="utf-8"))
    if manifest["id"] != bundle_cfg["book_id"]:
        errors.append(f"Bundle book_id mismatch: {manifest['id']} != {bundle_cfg['book_id']}")

    loaded: dict[str, dict] = {}
    for rel_path, fix_rel in bundle_cfg["files"].items():
        raw_bytes = (fixtures_dir / fix_rel).read_bytes().replace(b"\r\n", b"\n")
        expected = manifest["files"].get(rel_path)
        if expected is None:
            errors.append(f"Bundle file {rel_path!r} missing from manifest.files")
            continue
        actual_sha = hashlib.sha256(raw_bytes).hexdigest()
        if expected["bytes"] != len(raw_bytes):
            errors.append(f"Bundle file {rel_path!r} bytes mismatch: manifest={expected['bytes']}, actual={len(raw_bytes)}")
        if expected["sha256"] != actual_sha:
            errors.append(f"Bundle file {rel_path!r} sha256 mismatch: manifest={expected['sha256']}, actual={actual_sha}")
        loaded[rel_path] = parse_no_dups(raw_bytes.decode("utf-8"))

    assets_by_id = {a["id"]: a for a in manifest["assets"]}
    img_by_id = {img["id"]: img for img in manifest["images"]}

    # Check visual-prompts alignment
    if "index/visual-prompts.json" in loaded:
        vp = loaded["index/visual-prompts.json"]
        vp_ids = {e["asset_id"] for e in vp["entries"]}
        manifest_vp_ids = {a["id"] for a in manifest["assets"] if a["kind"] == "visual_prompt"}
        if vp_ids != manifest_vp_ids:
            errors.append(f"visual-prompts entries {vp_ids} != manifest visual_prompt assets {manifest_vp_ids}")
        for e in vp["entries"]:
            a = assets_by_id.get(e["asset_id"])
            if a and e["cannot_replace_reason"] is not None and len(a["image_ids"]) == 0:
                errors.append(f"visual_prompt {e['asset_id']} has cannot_replace_reason but no DM image_ids")

    # Check external refs in map-topology against same-book map-25d / map-topology
    for rel_path, doc in loaded.items():
        if doc.get("kind") == "map-topology":
            for node in doc["nodes"]:
                ext = node["external"]
                if ext is None:
                    continue
                target_asset = assets_by_id.get(ext["asset_id"])
                if target_asset is None:
                    errors.append(f"topology {doc['asset_id']} node {node['id']}: unknown external asset_id {ext['asset_id']!r}")
                    continue
                if ext["asset_id"] == doc["asset_id"]:
                    errors.append(f"topology {doc['asset_id']} node {node['id']}: self-referencing external")
                    continue
                target_doc = loaded.get(target_asset["path"])
                if target_doc is None:
                    errors.append(f"topology external target {target_asset['path']!r} not in bundle")
                    continue
                if target_doc["kind"] == "map-25d":
                    room_ids = {r["id"] for lvl in target_doc["levels"] for r in lvl["rooms"]}
                    if ext["node_id"] not in room_ids:
                        errors.append(f"topology external node_id {ext['node_id']!r} not in map-25d {ext['asset_id']} rooms")
                elif target_doc["kind"] == "map-topology":
                    tnode_ids = {n["id"] for n in target_doc["nodes"]}
                    if ext["node_id"] not in tnode_ids:
                        errors.append(f"topology external node_id {ext['node_id']!r} not in map-topology {ext['asset_id']} nodes")
                else:
                    errors.append(f"topology external target {ext['asset_id']!r} has invalid kind {target_doc['kind']!r}")

    # Check §2.3 player.input_sha256 and output_sha256
    for a in manifest["assets"]:
        p = a["player"]
        if p is None:
            continue
        in_paths = [a["path"]] + [img_by_id[iid]["path"] for iid in a["image_ids"]]
        calc_in = compute_input_sha256(
            manifest["id"], manifest["asset_version"], a["id"], p, manifest["files"], in_paths
        )
        if p["input_sha256"] != calc_in:
            errors.append(f"Asset {a['id']}: player.input_sha256 mismatch (expected {calc_in}, got {p['input_sha256']})")
        if p["format"] == "txt" and a["path"] in loaded:
            if p["output_sha256"] != loaded[a["path"]]["text_sha256"]:
                errors.append(f"Asset {a['id']}: txt output_sha256 != handout-text text_sha256")
        if p["format"] == "webp":
            img_path = img_by_id[p["image_id"]]["path"]
            if p["output_sha256"] != manifest["files"][img_path]["sha256"]:
                errors.append(f"Asset {a['id']}: webp output_sha256 != player image sha256")

    return errors


def check_appendix_a_sync(repo_root: Path, schema: dict) -> list[str]:
    plan_path = repo_root / "docs" / "IMAGE-DIGITIZATION-V2-PLAN.md"
    if not plan_path.exists():
        return ["docs/IMAGE-DIGITIZATION-V2-PLAN.md not found"]
    text = plan_path.read_text(encoding="utf-8")
    marker = "## 附录 A · 机器可读 JSON Schema"
    if marker not in text:
        return ["Appendix A heading not found in IMAGE-DIGITIZATION-V2-PLAN.md"]
    tail = text.split(marker, 1)[1]
    m = re.search(r"```json\n(.*?)\n```", tail, re.S)
    if not m:
        return ["Appendix A JSON code block not found"]
    try:
        app_schema = parse_no_dups(m.group(1))
    except Exception as e:
        return [f"Appendix A JSON parse error: {e}"]
    if app_schema != schema:
        return ["Appendix A JSON Schema differs from docs/schemas/bundled-assets-v2.schema.json"]
    return []


def main() -> int:
    parser = argparse.ArgumentParser(description="Validate bundled-assets-v2 schema and synthetic fixtures.")
    parser.add_argument("--report", help="Optional path to write JSON validation report.")
    args = parser.parse_args()

    script_dir = Path(__file__).resolve().parent
    repo_root = script_dir.parent.parent
    schema_path = script_dir / "bundled-assets-v2.schema.json"
    fixtures_dir = script_dir / "fixtures" / "bundled-assets-v2"

    schema = parse_no_dups(schema_path.read_text(encoding="utf-8"))
    manifest = parse_no_dups((fixtures_dir / "fixtures-manifest.json").read_text(encoding="utf-8"))

    appendix_errors = check_appendix_a_sync(repo_root, schema)

    results = {
        "schema_valid": len(appendix_errors) == 0,
        "appendix_a_synced": len(appendix_errors) == 0,
        "appendix_a_errors": appendix_errors,
        "defs_count": len(schema["$defs"]),
        "valid": [],
        "bundles": [],
        "invalid": [],
    }
    failed = len(appendix_errors)
    if appendix_errors:
        print(f"FAIL appendix A sync: {appendix_errors}")

    for item in manifest["valid"]:
        fpath = fixtures_dir / item["file"]
        raw = fpath.read_text(encoding="utf-8")
        obj = parse_no_dups(raw)
        err_top = validate_schema(obj, schema, schema)
        err_branch = validate_schema(obj, schema["$defs"][item["branch"]], schema)
        err_sem = validate_semantics(obj, item["branch"])
        errs = err_top + err_branch + err_sem
        ok = len(errs) == 0
        results["valid"].append({"file": item["file"], "branch": item["branch"], "passed": ok, "errors": errs})
        if not ok:
            failed += 1
            print(f"FAIL valid {item['file']}: {errs}")

    for bcfg in manifest.get("bundles", []):
        berrs = validate_bundle(bcfg, fixtures_dir)
        ok = len(berrs) == 0
        results["bundles"].append({"book_id": bcfg["book_id"], "passed": ok, "errors": berrs})
        if not ok:
            failed += 1
            print(f"FAIL bundle {bcfg['book_id']}: {berrs}")

    for item in manifest["invalid"]:
        fpath = fixtures_dir / item["file"]
        raw = fpath.read_text(encoding="utf-8")
        actual_layer = None
        detail = ""
        try:
            obj = parse_no_dups(raw)
        except Exception as e:
            actual_layer = "parser"
            detail = str(e)
            # Single-factor guarantee for parser duplicate-key fixtures:
            # if parsed permissively (last-key-wins), it MUST pass schema + semantic!
            permissive_obj = json.loads(raw)
            p_err = (
                validate_schema(permissive_obj, schema, schema)
                + validate_schema(permissive_obj, schema["$defs"][item["branch"]], schema)
                + validate_semantics(permissive_obj, item["branch"])
            )
            if p_err:
                actual_layer = "parser_not_single_factor"
                detail = f"Duplicate-key fixture also failed schema/semantic: {p_err[0]}"

        if actual_layer is None:
            err_branch = validate_schema(obj, schema["$defs"][item["branch"]], schema)
            err_top = validate_schema(obj, schema, schema)
            if err_branch or err_top:
                actual_layer = "schema"
                detail = (err_branch or err_top)[0]
            else:
                err_sem = validate_semantics(obj, item["branch"])
                if err_sem:
                    actual_layer = "semantic"
                    detail = err_sem[0]

        ok = actual_layer == item["reject_layer"]
        results["invalid"].append(
            {
                "file": item["file"],
                "branch": item["branch"],
                "expected_layer": item["reject_layer"],
                "actual_layer": actual_layer,
                "passed": ok,
                "detail": detail,
            }
        )
        if not ok:
            failed += 1
            print(f"FAIL invalid {item['file']}: expected {item['reject_layer']}, got {actual_layer} ({detail})")

    if args.report:
        report_path = Path(args.report)
        report_path.parent.mkdir(parents=True, exist_ok=True)
        report_path.write_text(json.dumps(results, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    v_ok = sum(1 for x in results["valid"] if x["passed"])
    b_ok = sum(1 for x in results["bundles"] if x["passed"])
    i_ok = sum(1 for x in results["invalid"] if x["passed"])
    print(
        f"bundled-assets-v2 contract check: appendix_sync={'OK' if not appendix_errors else 'FAIL'}, "
        f"valid={v_ok}/{len(results['valid'])}, bundles={b_ok}/{len(results['bundles'])}, "
        f"invalid={i_ok}/{len(results['invalid'])}, failures={failed}"
    )
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
