"""Stat-block parse, validate and cross-check.

For every stat block in the assembled book (2014 `**Armor Class** 12` /
`**Challenge** 3 (700 XP)` and 2024 `AC 17 ... HP 33 (5d8 + 5) ... CR 2 (XP 450;
PB +2)` layouts) the numbers are read and checked:

- ability modifiers against scores (and OCR digit confusions l/I/o/O)
- HP against the average of its hit dice (n*(d+1)/2 rounded down + bonus)
- XP and proficiency bonus against the challenge rating
- AC / HP against the local combat data with the same name (when given)

Blocks that pass get no marker; any other block gets one line
`> ⚠ Stat block check: ...; check PDF p.N.` right before it, in both editions,
so Markdown alone is trustworthy where it is not marked.
"""

import re

CR_XP = {
    "0": (0, 10), "1/8": (25,), "1/4": (50,), "1/2": (100,), "1": (200,), "2": (450,), "3": (700,),
    "4": (1100,), "5": (1800,), "6": (2300,), "7": (2900,), "8": (3900,), "9": (5000,),
    "10": (5900,), "11": (7200,), "12": (8400,), "13": (10000,), "14": (11500,), "15": (13000,),
    "16": (15000,), "17": (18000,), "18": (20000,), "19": (22000,), "20": (25000,), "21": (33000,),
    "22": (41000,), "23": (50000,), "24": (62000,), "25": (75000,), "26": (90000,),
    "27": (105000,), "28": (120000,), "29": (135000,), "30": (155000,),
}

MARK = "> ⚠ Stat block check"
ANCHOR_RE = re.compile(r'<a id="p(\d+)"></a>')
_DIG = str.maketrans({"l": "1", "I": "1", "i": "1", "o": "0", "O": "0", "t": "1", "r": "1", "−": "-", "–": "-", "—": "-"})
_SIGN = r"[+\-−–]\s?[\dlIoOt]{1,2}"
START_RE = re.compile(
    r"\*\*Armor Class\*\*"
    r"|\bArmo\.?r\s*Class\b[*_]*\s*[\dlIoO]?"
    r"|(?:^|[\s|])[*_]*AC[*_]*\s*(?:[\dlIoO]{1,2}|[tr]\d|l['’]l)\b",
    re.M,
)
HP_START_RE = re.compile(
    r"(?:Hit\s*Points|\bHP)[*_']*\s*[\dlIoOs]{1,4}\s*\(\s*[\dlIoO]{1,2}\s*d\s*[\dlIoO]{1,2}",
    re.M,
)
AC_RE = re.compile(r"(?:Armo\.?r\s*Class|\bAC)[*_]*\s*([\dlIoO]{1,2}|[tr]\d|l['’]l)\b")
HP_RE = re.compile(
    r"(?:Hit\s*Points|\bHP)[*_']*\s*([\dlIoOs]{1,4})\s*\(\s*([\dlIoO]{1,2})\s*d\s*([\dlIoO]{1,2})"
    r"\s*(?:([+\-−–])\s*([\dlIoOa]{1,4}))?\s*\)"
)
CR14_RE = re.compile(r"Challenge[*_]*\s*(\d{1,2}(?:/\d)?)\s*\(\s*([\d,]+)\s*XP\)")
PB14_RE = re.compile(r"Proficiency Bonus[*_]*\s*([+\-]\d)")
CR24_RE = re.compile(r"\b[cC][rR][*_]*\s*([\dlIoO]{1,2}(?:/[\dlIoO])?)\s*\(\s*XP\s*([\d,]+)(?:[^)]*?PB\s*([+\-]\d))?")
TRIPLE_RE = re.compile(
    r"(?:^|\s)[*_]*([^\s\d|*_]{2,5})[*_.]*\s*([\dlIoO]{1,2})\s+(" + _SIGN + r")\s+(" + _SIGN + r")(?=\s|$)"
)
LABELED_PAIR_RE = re.compile(
    r"(?:^|\s)[*_]*([^\s\d|*_]{2,5})[*_.]*\s*([\dlIoO]{1,2})\s*\(\s*(" + _SIGN + r")\s*\)"
)
PAIR_RE = re.compile(r"\b([\dlIoO]{1,2})\s*\(\s*(" + _SIGN + r")\s*\)")
HEAD_RE = re.compile(r"^#{1,6}\s+(.+?)\s*$")
BOLD_NAME_RE = re.compile(r"^\*\*([A-Z][A-Za-z0-9'’ \-.,]{1,48})\*\*(?:\s+_[^_]+_)?\s*$")
ABILS = ["str", "dex", "con", "int", "wis", "cha"]

_ABIL_MAP = {
    "str": "str", "srn": "str", "sfr": "str", "srr": "str", "st": "str", "sfn": "str",
    "dex": "dex", "drx": "dex", "oex": "dex", "dpx": "dex", "dfx": "dex", "oex": "dex",
    "con": "con", "coh": "con", "cdn": "con", "cun": "con", "com": "con", "cqn": "con", "c0n": "con",
    "int": "int", "lnr": "int", "lnt": "int", "inr": "int", "jnt": "int", "tnt": "int", "lhr": "int",
    "wis": "wis", "wls": "wis", "wrs": "wis", "urs": "wis", "mrs": "wis", "wjs": "wis", "vis": "wis", "wfs": "wis",
    "cha": "cha", "cxr": "cha", "cna": "cha", "cma": "cha", "gha": "cha", "cra": "cha", "chr": "cha", "cxa": "cha",
}

_HTML_TAG_RE = re.compile(r"</?(?:mark|u|sup|sub|span|b|i|em|strong|br)\b[^>]*>", re.I)
_SPACED_ABIL_RE = re.compile(
    r"\b(S)\s+(tr|TR)\b|\b(D)\s+(ex|EX)\b|\b(C)\s+(on|ON)\b|\b(I)\s+(nt|NT)\b|\b(W)\s+(is|IS)\b|\b(C)\s+(ha|HA)\b"
)

_NON_MONSTER_HEADS = {
    "actions", "traits", "reactions", "bonus actions", "legendary actions",
    "lair actions", "mythic actions", "spellcasting", "creature stat blocks",
    "stat blocks", "equipment", "gear", "regional effects",
}

_BARRIER_RE = re.compile(
    r'^<a id="p\d+"></a>|^---+|^#{1,6}\s+(?:actions|traits|reactions|bonus actions|legendary actions|lair actions)\b'
    r"|\bChallenge\b|\bCR\s+\d|\bHit\s*Points\b|\*\*HP\*\*|\bHP\s+\d+\s*\(",
    re.I,
)


def _canon_abil(raw):
    s = raw.strip("*_.:! ").lower()
    s = s.replace("0", "o").replace("1", "l").replace("5", "s").replace("ü", "u").replace("ï", "i")
    s = re.sub(r"[^a-z]", "", s)
    return _ABIL_MAP.get(s)


def _n(s):
    try:
        cleaned = str(s).replace("'", "").replace("’", "").translate(_DIG).replace(" ", "").replace(",", "")
        return int(cleaned)
    except ValueError:
        return None


def modifier(score):
    return (score - 10) // 2


def pb_for_cr(cr):
    v = 0 if "/" in cr else int(cr)
    return 2 + max(0, (v - 1) // 4) if v > 0 else 2


def norm_name(s):
    return re.sub(r"[^a-z0-9]+", " ", s.lower()).strip()


def _parse_abilities(flat):
    """Parse ability scores bound by label (never blind positional CON).

    Returns (abilities_list, abilities_by_name) or (None, None).
    """
    # 1. 2024 triple format: STR 16 +3 +3 (supports **STR**, **Str**21, OCR labels)
    by_name = {}
    for raw_lbl, s, md, _ in TRIPLE_RE.findall(flat):
        k = _canon_abil(raw_lbl)
        if k and k not in by_name:
            by_name[k] = (_n(s), _n(md))
    if len(by_name) >= 4:
        return [by_name.get(k, (None, None)) for k in ABILS], by_name

    # 2. Labeled 2014 pairs: STR 10 (+0) DEX 15 (+2) ...
    by_name = {}
    for raw_lbl, s, md in LABELED_PAIR_RE.findall(flat):
        k = _canon_abil(raw_lbl)
        if k and k not in by_name:
            by_name[k] = (_n(s), _n(md))
    if len(by_name) >= 4:
        return [by_name.get(k, (None, None)) for k in ABILS], by_name

    # 3. Classic 2014 header-then-row pairs: STR DEX CON INT WIS CHA followed by 6 score (mod) pairs
    # Normalize spaced small-caps in header like "C O N", "W IS"
    header_norm = re.sub(r"\bC\s+O\s*N\b|\bCO\s+N\b", "CON", flat)
    header_norm = re.sub(r"\bW\s+I\s*S\b|\bWI\s+S\b", "WIS", header_norm)
    hdr_m = re.search(r"\bSTR\b.{0,40}\bDEX\b.{0,40}\bCON\b.{0,40}\bINT\b.{0,40}\bWIS\b.{0,40}\bCHA\b", header_norm, re.I)
    if hdr_m:
        tail = header_norm[hdr_m.end():]
        pairs = PAIR_RE.findall(tail)
        if len(pairs) >= 6:
            ab_list = [(_n(s), _n(md)) for s, md in pairs[:6]]
            return ab_list, dict(zip(ABILS, ab_list))

    # 4. Fallback: 6+ pairs when no labels matched
    pairs = PAIR_RE.findall(flat)
    if len(pairs) >= 6:
        ab_list = [(_n(s), _n(md)) for s, md in pairs[:6]]
        return ab_list, dict(zip(ABILS, ab_list))

    return None, None


def parse(text):
    """Numbers of one stat block (missing fields are absent)."""
    out = {}
    m = AC_RE.search(text)
    if m:
        out["ac"] = _n(m.group(1))
    m = HP_RE.search(text)
    if m:
        out["hp"] = _n(m.group(1))
        out["hd"] = (_n(m.group(2)), _n(m.group(3)))
        bonus = _n(m.group(5)) if m.group(5) else 0
        if bonus is not None and m.group(4) in ("-", "−", "–"):
            bonus = -bonus
        out["hp_bonus"] = bonus
    m = CR14_RE.search(text)
    if m:
        out["cr"], out["xp"] = m.group(1), _n(m.group(2))
        pb = PB14_RE.search(text)
        if pb:
            out["pb"] = _n(pb.group(1))
    else:
        m = CR24_RE.search(text)
        if m:
            cr_raw = m.group(1).translate(_DIG)
            out["cr"], out["xp"] = cr_raw, _n(m.group(2))
            if m.group(3):
                out["pb"] = _n(m.group(3))
    cleaned = _HTML_TAG_RE.sub(" ", text).replace("|", " ").replace("*", "").replace("_", "")
    cleaned = _SPACED_ABIL_RE.sub(lambda m: "".join(g for g in m.groups() if g), cleaned)
    flat = " ".join(cleaned.split())
    ab_list, ab_map = _parse_abilities(flat)
    if ab_list is not None:
        out["abilities"] = ab_list
        out["abilities_by_name"] = ab_map
    return out


def check(block, known=None, name=""):
    """(status, issues): status is ok | fail | incomplete."""
    issues, missing = [], []
    for k in ("ac", "hp", "abilities", "cr"):
        if block.get(k) is None:
            missing.append({"ac": "AC", "hp": "HP", "abilities": "abilities", "cr": "CR"}[k])
    hp, hd = block.get("hp"), block.get("hd")
    if hp is not None and hd and None not in hd and block.get("hp_bonus") is not None:
        n, d = hd
        avg = n * (d + 1) // 2 + block["hp_bonus"]
        if avg != hp:
            issues.append(f"HP {hp} ≠ {n}d{d}{block['hp_bonus']:+d} (average {avg})")
        ab_map = block.get("abilities_by_name")
        if ab_map is not None:
            con = ab_map.get("con")
        else:
            ab = block.get("abilities")
            con = ab[2] if ab and len(ab) >= 3 else None
        if con and con[0] is not None and n and block["hp_bonus"] != n * modifier(con[0]):
            issues.append(f"HP bonus {block['hp_bonus']:+d} ≠ {n} × CON mod {modifier(con[0]):+d}")
    for i, (score, mod) in enumerate(block.get("abilities") or []):
        if score is None or mod is None or not 1 <= score <= 30:
            issues.append(f"{ABILS[i].upper()} unreadable")
        elif modifier(score) != mod:
            issues.append(f"{ABILS[i].upper()} {score} has modifier {modifier(score):+d}, not {mod:+d}")
    cr = block.get("cr")
    if cr is not None:
        if cr not in CR_XP:
            issues.append(f"CR {cr} unknown")
        else:
            if block.get("xp") is not None and block["xp"] not in CR_XP[cr]:
                issues.append(f"CR {cr} is {CR_XP[cr][-1]} XP, not {block['xp']}")
            if block.get("pb") is not None and block["pb"] != pb_for_cr(cr):
                issues.append(f"CR {cr} has PB +{pb_for_cr(cr)}, not {block['pb']:+d}")
    if known and name:
        k = known.get(norm_name(name))
        if k:
            if k.get("ac") is not None and block.get("ac") is not None and k["ac"] != block["ac"]:
                issues.append(f"AC {block['ac']} ≠ combat data {k['ac']}")
            if k.get("hp") is not None and hp is not None and k["hp"] != hp:
                issues.append(f"HP {hp} ≠ combat data {k['hp']}")
    if issues:
        return "fail", issues + ([f"not read: {', '.join(missing)}"] if missing else [])
    if missing:
        return "incomplete", [f"not read: {', '.join(missing)}"]
    return "ok", []


def _clean_title(raw):
    t = raw.strip("*_.: ")
    return t.title() if t.isupper() else t


def _name_before(lines, i):
    """Find the creature heading immediately preceding statblock line `i`,
    stopping at page anchors or prior statblock boundaries to avoid cross-column bleed."""
    for j in range(i - 1, max(-1, i - 7), -1):
        ln = lines[j].strip()
        if not ln:
            continue
        if _BARRIER_RE.search(ln):
            break
        m = HEAD_RE.match(ln)
        if m:
            title = _clean_title(m.group(1))
            low = title.lower()
            if low in _NON_MONSTER_HEADS or low.startswith("appendix "):
                continue
            return title
        bm = BOLD_NAME_RE.match(ln)
        if bm:
            title = _clean_title(bm.group(1))
            if title.lower() not in _NON_MONSTER_HEADS:
                return title
    return ""


def annotate(md, known=None):
    """Insert ⚠ lines before failing / incomplete blocks; returns (md, results)
    with one {page, name, status, issues} per block."""
    lines = md.split("\n")
    lines = [ln for ln in lines if not ln.startswith(MARK)]  # idempotent
    starts, page, pages = [], 0, {}
    for i, ln in enumerate(lines):
        a = ANCHOR_RE.match(ln)
        if a:
            page = int(a.group(1))
        pages[i] = page
        stripped = ln.lstrip()
        if stripped.startswith(">"):
            continue
        if START_RE.search(ln):
            if starts and i - starts[-1] < 3:
                continue
            starts.append(i)
        elif HP_START_RE.search(ln):
            # Fallback when AC line was garbled/missing: only if not right after an AC start
            if not starts or i - starts[-1] > 5:
                starts.append(i)
    results, inserts = [], {}
    for k, s in enumerate(starts):
        end = min(starts[k + 1] if k + 1 < len(starts) else len(lines), s + 65)
        text = "\n".join(lines[s:end])
        b = parse(text)
        if "hp" not in b and "cr" not in b:
            continue  # prose mentioning AC, not a stat block
        name = _name_before(lines, s)
        status, issues = check(b, known, name)
        p = pages.get(s, 0)
        results.append({"page": p, "name": name, "status": status, "issues": issues})
        if status != "ok":
            where = f"check PDF p.{p}" if p else "check the PDF"
            inserts[s] = f"{MARK}: {'; '.join(issues)}; {where}."
    out = []
    for i, ln in enumerate(lines):
        if i in inserts:
            out.append(inserts[i])
        out.append(ln)
    return "\n".join(out), results


def load_known(paths):
    """{normalized name or id: {ac, hp}} from combat-sim yaml files (creatures:)."""
    try:
        import yaml
    except ImportError:  # pragma: no cover
        return {}
    import os

    known = {}
    files = []
    for p in paths:
        if os.path.isdir(p):
            for root, dirs, names in os.walk(p):
                dirs[:] = [d for d in dirs if not d.startswith(".")]
                files += [os.path.join(root, n) for n in names if n.endswith((".yaml", ".yml"))]
        elif os.path.isfile(p):
            files.append(p)
    for f in sorted(files):
        try:
            with open(f, encoding="utf-8") as fh:
                data = yaml.safe_load(fh)
        except Exception:
            continue
        for c in (data or {}).get("creatures", []) if isinstance(data, dict) else []:
            if not isinstance(c, dict):
                continue
            rec = {"ac": c.get("ac") if isinstance(c.get("ac"), int) else None,
                   "hp": c.get("hp") if isinstance(c.get("hp"), int) else None}
            for key in (c.get("name"), c.get("id")):
                if key:
                    known[norm_name(str(key).replace("-", " "))] = rec
    return known
