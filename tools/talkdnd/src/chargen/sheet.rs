use super::*;

/// Six 4d6dl1 rolls through the shared combat-sim dice engine.
pub fn roll_pool(rng: &mut dyn DiceRng) -> Result<(Vec<i32>, Vec<String>)> {
    let mut v = Vec::new();
    let mut t = Vec::new();
    for _ in 0..6 {
        let o = roll_command("4d6dl1", RollMode::Normal, None, false, rng)?;
        v.push(o.total);
        t.push(o.text);
    }
    Ok((v, t))
}

/// `str=15,dex=14` or `str=15 dex=14`.
pub fn parse_abilities(args: &[String]) -> Result<BTreeMap<String, i32>> {
    let mut m = BTreeMap::new();
    for part in args
        .iter()
        .flat_map(|a| a.split(','))
        .filter(|s| !s.trim().is_empty())
    {
        let (k, v) = part
            .split_once('=')
            .with_context(|| format!("`{part}`: use ability=value"))?;
        let k = k.trim().to_lowercase();
        if !ABILITIES.contains(&k.as_str()) {
            bail!("unknown ability `{k}` (str dex con int wis cha)");
        }
        let v: i32 = v
            .trim()
            .trim_start_matches('+')
            .parse()
            .with_context(|| format!("`{part}`: not a number"))?;
        if m.insert(k.clone(), v).is_some() {
            bail!("{k} given twice");
        }
    }
    Ok(m)
}

pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for ch in s.trim().chars() {
        if matches!(ch, '\'' | '\u{2019}') {
            // "King's" -> "kings", matching the adventure folder names.
            continue;
        }
        if ch.is_alphanumeric() {
            out.extend(ch.to_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// A safe id for file names and references: lowercase ASCII letters, digits
/// and hyphens, starting with a letter or digit.
pub fn valid_id(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    s.len() <= 80
        && (first.is_ascii_lowercase() || first.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Precise free-text → spell-id mapping (D-9): the text is either already an
/// id, or its slug equals an id ("Magic Missile" → magic-missile). No fuzzy
/// matching — anything else goes to `legacy` for the DM to map.
pub fn map_spell_text(text: &str, universe: &BTreeMap<String, u8>) -> Option<String> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if universe.contains_key(t) {
        return Some(t.to_string());
    }
    let s = slug(t);
    if universe.contains_key(&s) {
        return Some(s);
    }
    None
}

/// Map a whole free-text list; returns the mapped ids in input order and the
/// unmatched originals (for `legacy`).
pub fn map_spell_texts(
    texts: &[String],
    universe: &BTreeMap<String, u8>,
) -> (Vec<String>, Vec<String>) {
    let mut mapped = Vec::new();
    let mut legacy = Vec::new();
    for t in texts {
        match map_spell_text(t, universe) {
            Some(id) => {
                if !mapped.contains(&id) {
                    mapped.push(id);
                }
            }
            None => legacy.push(t.clone()),
        }
    }
    (mapped, legacy)
}

/// Structured lists from the free-text `set spells` input (v1.6 T3): the
/// precise D-9 mapping against the class universe; unmatched names go to
/// `legacy`. `None` when the class is unset, has no data or is not a
/// caster — the old free-text path keeps working in those cases.
pub fn spell_lists_from_text(
    c: &Creation,
    book: Option<&crate::classdata::Book>,
) -> Option<crate::charsheet::SpellLists> {
    if !c.spells_done {
        return None;
    }
    let class = c.class.as_deref()?;
    let srd = crate::classdata::Book::srd(c.rs());
    let book = book.unwrap_or(&srd);
    let cd = book.class(class)?;
    let mode = crate::classdata::spell_mode(cd)?;
    let universe =
        crate::classdata::spell_universe(book, cd, c.subclass.as_deref(), c.level.max(1), None);
    let (mapped, legacy) = map_spell_texts(&c.spells, &universe);
    let mut lists = crate::charsheet::SpellLists {
        version: 1,
        mode: mode.clone(),
        ability: cd
            .spell_ability
            .clone()
            .or_else(|| {
                crate::data::class(class)
                    .and_then(|c| c.spell_ability)
                    .map(str::to_string)
            })
            .unwrap_or_default(),
        ..Default::default()
    };
    for id in mapped {
        let level = universe.get(&id).copied().unwrap_or(0);
        let target = if level == 0 {
            &mut lists.cantrips
        } else {
            match mode.as_str() {
                "known" => &mut lists.known,
                "spellbook" => &mut lists.book,
                _ => &mut lists.prepared,
            }
        };
        target.push(id);
    }
    lists.legacy = legacy;
    // §3.9: the selected subclass's unlocked always_prepared grants seed the
    // list at creation (no terrain yet at chargen — terrain-grouped grants
    // need `spells terrain` + `spells sync` afterwards). Not counted, and a
    // spell the player typed into `set spells` keeps its routed list.
    for id in
        crate::classdata::always_prepared_grants(cd, c.subclass.as_deref(), c.level.max(1), None)
    {
        if !lists.always_prepared.contains(&id)
            && !lists.cantrips.contains(&id)
            && !lists.known.contains(&id)
            && !lists.prepared.contains(&id)
            && !lists.book.contains(&id)
            && !lists.arcanum.contains(&id)
        {
            lists.always_prepared.push(id);
        }
    }
    Some(lists)
}

/// The `- <name>` lines of a Markdown sheet's `## 法术` section (the
/// generated `- 无` placeholder skipped). Used by the schema-10 migration;
/// T3's `spells adopt` reuses it.
pub fn markdown_spells(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut at = false;
    for l in body.lines() {
        let t = l.trim();
        if t.starts_with("## ") {
            at = t == "## 法术";
            continue;
        }
        if at {
            if let Some(name) = t.strip_prefix("- ") {
                let name = name.trim();
                if !name.is_empty() && name != "无" {
                    out.push(name.to_string());
                }
            }
        }
    }
    out
}

fn yaml_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Character sheet Markdown with a combat yaml block built from the same numbers.
pub fn sheet(c: &Creation, player: &str) -> Result<(String, String)> {
    sheet_with(c, player, &crate::classdata::Book::srd(c.rs()), None)
}

/// Sheet using SRD plus local data; `root` is the LetsPlay folder (for import hints).
pub fn sheet_with(
    c: &Creation,
    player: &str,
    book: &crate::classdata::Book,
    root: Option<&Path>,
) -> Result<(String, String)> {
    let g = crate::classdata::generate(c, book, root);
    let name = c.name.clone().context("name not set")?;
    let cls = c.class.clone().context("class not set")?;
    let scores = c.final_scores();
    let mods = c.mods();
    let lvl = c.level.max(1);
    let prof = data::prof_bonus(lvl);
    let hp = c.hp().unwrap_or(1);
    let ac = c.ac();
    let sp = c.species.as_deref().and_then(|s| data::species(c.rs(), s));
    let speed = sp.map(|s| s.speed).unwrap_or(30);
    let size = sp.map(|s| s.size).unwrap_or("medium");
    let cdat = data::class(&cls);
    let saves: Vec<&str> = cdat.map(|x| x.saves.to_vec()).unwrap_or_default();
    let mut skills: Vec<String> = c.granted_skills();
    for s in &c.skills {
        if !skills.contains(s) {
            skills.push(s.clone());
        }
    }
    let id = slug(&name);
    let mut md = String::new();
    md += &format!("# {name}——角色卡\n\n");
    md += &format!(
        "- **玩家**：{player}\n- **规则**：{}\n- **冒险**：{}\n",
        c.rs(),
        c.adventure.as_deref().unwrap_or("-")
    );
    md += &format!(
        "- **等级**：{cls}{} {lvl}　**种族**：{}　**背景**：{}\n",
        c.subclass
            .as_deref()
            .map(|s| format!("（{s}）"))
            .unwrap_or_default(),
        c.species.as_deref().unwrap_or("-"),
        c.background.as_deref().unwrap_or("-")
    );
    if let Some(p) = &c.personality {
        md += &format!("- **性格**：{p}\n");
    }
    if let Some(fs) = &c.fighting_style {
        let st = crate::options::style(fs);
        md += &format!(
            "- **战斗风格**：{}{}\n",
            st.map(|s| format!("{}（{}）", s.zh, s.name))
                .unwrap_or(fs.clone()),
            st.map(|s| format!("——{}", s.effect)).unwrap_or_default()
        );
    }
    md += "\n## 属性\n\n| 属性 | 分数 | 调整值 |\n|------|------|--------|\n";
    for a in data::ABILITIES {
        md += &format!("| {a} | {} | {:+} |\n", scores[a], mods[a]);
    }
    md += &format!(
        "\n（生成方式：{}；基础 {}；加值 {}）\n",
        c.method.as_deref().unwrap_or("-"),
        data::ABILITIES
            .iter()
            .map(|a| c.scores.get(*a).copied().unwrap_or(0).to_string())
            .collect::<Vec<_>>()
            .join("/"),
        {
            let mut all = c.fixed_asi();
            for (k, v) in &c.asi {
                *all.entry(k.clone()).or_insert(0) += v;
            }
            let s: Vec<String> = all
                .iter()
                .filter(|(_, v)| **v != 0)
                .map(|(k, v)| format!("{k}{v:+}"))
                .collect();
            if s.is_empty() {
                "无".to_string()
            } else {
                s.join(" ")
            }
        }
    );
    md += &species_traits_md(sp);
    md += &format!("\n## 战斗数据\n\n- **熟练加值**：+{prof}\n- **生命值**：{hp}\n- **护甲等级**：{ac}\n- **速度**：{speed} 尺\n- **先攻**：{:+}\n", mods["dex"]);
    md += &format!("- **豁免熟练**：{}\n", saves.join(", "));
    md += "\n## 技能（已含熟练加值）\n\n";
    for s in &skills {
        let a = data::skill_ability(s).unwrap_or("int");
        md += &format!("- {s} {:+}\n", mods[a] + prof);
    }
    md += &gen_md(&g, prof);
    md += "\n## 装备\n\n";
    md += &format!(
        "- 护甲：{}{}\n",
        c.armor.as_deref().unwrap_or("none"),
        if c.shield { " + 盾牌" } else { "" }
    );
    for e in c.all_items(Some(book)) {
        md += &format!("- {e}\n");
    }
    let gold = c.class_gold + c.background_pack(Some(book)).gold;
    if gold > 0 {
        md += &format!("- 起始金币：{gold} gp（`chargen confirm` 时记入钱袋）\n");
    }
    md += "\n## 法术\n\n";
    if c.spells.is_empty() {
        md += "- 无\n";
    }
    for s in &c.spells {
        md += &format!("- {s}\n");
    }

    let mut y = String::new();
    y += &format!("id: {id}\nname: {}\nkind: pc\nside: party\nsize: {size}\ncreature_type: humanoid\nlevel: {lvl}\n", yaml_str(&name));
    if let Some(s) = sp.filter(|s| s.darkvision > 0) {
        y += &format!("senses: \"Darkvision {} 尺\"\n", s.darkvision);
    }
    if let Some(s) = sp.filter(|s| !s.resistances.is_empty()) {
        y += &format!("resistances: [{}]\n", s.resistances.join(", "));
    }
    y += &format!(
        "ac: {ac}\nhp: {hp}\nspeed: {{walk: {speed}}}\ninit_bonus: {}\nprof: {prof}\n",
        mods["dex"]
    );
    y += &format!(
        "abilities: {{{}}}\n",
        data::ABILITIES
            .iter()
            .map(|a| format!("{a}: {}", scores[*a]))
            .collect::<Vec<_>>()
            .join(", ")
    );
    y += &format!(
        "saves: {{{}}}\n",
        saves
            .iter()
            .map(|a| format!("{a}: {}", mods[*a] + prof))
            .collect::<Vec<_>>()
            .join(", ")
    );
    y += &format!(
        "skills: {{{}}}\n",
        skills
            .iter()
            .map(|s| format!(
                "{s}: {}",
                mods[data::skill_ability(s).unwrap_or("int")] + prof
            ))
            .collect::<Vec<_>>()
            .join(", ")
    );
    if let Some(a) = cdat.and_then(|x| x.spell_ability) {
        y += &format!(
            "spellcasting: {{ability: {a}, attack: {}, dc: {}}}\n",
            mods[a] + prof,
            8 + mods[a] + prof
        );
    }
    y += &gen_yaml(&g, &spell_refs_yaml(c, &g, book));
    y += &format!(
        "notes: {}\n",
        yaml_str(&format!(
            "{cls} {lvl}. Generated by talkdnd from SRD/local data; features without a combat ref are handled by the DM."
        ))
    );
    md += "\n## 战斗数据块（combat-sim）\n\n> 由 `talkdnd chargen sheet` 生成，与上文数值一致。攻击、资源与职业特性由程序按 SRD/本地数据生成；没有 combat-sim 引用的特性由 DM 裁定。改角色卡时重新运行 `chargen sheet`。\n\n```combat yaml\n";
    md += &y;
    md += "```\n";
    Ok((id, md))
}

/// Species traits section for the sheet (senses, speed, resistances, traits).
fn species_traits_md(sp: Option<&data::Species>) -> String {
    let Some(sp) = sp else {
        return String::new();
    };
    let mut md = String::new();
    md += "\n## 种族特性\n\n";
    md += &format!(
        "- **视觉**：{}\n",
        if sp.darkvision > 0 {
            format!("黑暗视觉 {} 尺", sp.darkvision)
        } else {
            "无黑暗视觉".to_string()
        }
    );
    md += &format!("- **速度**：{} 尺\n", sp.speed);
    md += &format!(
        "- **伤害抗性**：{}\n",
        if sp.resistances.is_empty() {
            "无".to_string()
        } else {
            sp.resistances.join("、")
        }
    );
    for (name, summary) in sp.traits {
        md += &format!("- **{name}**：{summary}\n");
    }
    md
}

fn gen_md(g: &crate::classdata::Generated, _prof: i32) -> String {
    let mut md = String::new();
    md += "\n## 攻击\n\n| 攻击 | 命中 | 伤害 | 射程/触及 | 备注 |\n|------|------|------|-----------|------|\n";
    for a in &g.attacks {
        let reach = match (a.reach, a.range) {
            (Some(r), Some([n, l])) => format!("{r} 尺；投掷 {n}/{l}"),
            (Some(r), None) => format!("{r} 尺"),
            (None, Some([n, l])) => format!("{n}/{l}"),
            _ => "-".into(),
        };
        let mut note = a.properties.join(", ");
        if let Some(m) = &a.mastery {
            note += &format!("{}精通 {m}", if note.is_empty() { "" } else { "；" });
        }
        if !a.note.is_empty() {
            note += &format!("{}{}", if note.is_empty() { "" } else { "；" }, a.note);
        }
        md += &format!(
            "| {} | {:+} | {} {} | {reach} | {} |\n",
            a.name,
            a.to_hit,
            a.dice,
            a.dtype,
            if note.is_empty() { "-".into() } else { note }
        );
    }
    if let Some(n) = g.mastery {
        md += &format!("\n武器精通：可选 {n} 种（`chargen set masteries`）。\n");
    }
    md += "\n## 资源\n\n";
    for r in &g.resources {
        let rc = match r.recharge.as_str() {
            "short" => "短休恢复",
            "long" => "长休恢复",
            o => o,
        };
        let sr = r
            .short_regain
            .map(|n| format!("，短休恢复 {n}"))
            .unwrap_or_default();
        md += &format!(
            "- {}：{}（{rc}{sr}）",
            r.name,
            if r.max >= 99 {
                "无限".to_string()
            } else {
                r.max.to_string()
            }
        );
        if let Some(n) = &r.notes {
            md += &format!("　{n}");
        }
        md += "\n";
    }
    if !g.slots.is_empty() {
        let s: Vec<String> = g
            .slots
            .iter()
            .enumerate()
            .map(|(i, n)| format!("{}环×{n}", i + 1))
            .collect();
        md += &format!("- 法术位：{}（长休恢复）\n", s.join("　"));
    }
    if let Some((n, l)) = g.pact {
        md += &format!("- 契约法术位：{n} 个 {l} 环（短休恢复）\n");
    }
    if let Some(n) = g.cantrips {
        md += &format!("- 戏法：{n}\n");
    }
    if let Some((k, n)) = g.spells {
        md += &format!("- {k}：{n}\n");
    }
    if !g.features.is_empty() {
        md += "\n## 职业特性\n\n";
        for (l, n, s) in &g.features {
            md += &format!("- {l} 级 **{n}**：{s}\n");
        }
    }
    if !g.warnings.is_empty() {
        md += "\n## 待补（DM）\n\n";
        for w in &g.warnings {
            md += &format!("- {w}\n");
        }
    }
    md
}

fn gen_yaml(g: &crate::classdata::Generated, spell_refs: &str) -> String {
    let mut y = String::new();
    let mut res: Vec<String> = Vec::new();
    for r in &g.resources {
        let mut e = format!("{{max: {}, recharge: {}", r.max, r.recharge);
        if let Some(n) = r.short_regain {
            e += &format!(", short_rest_regain: {n}");
        }
        if r.id == "hit-dice" {
            if let Some(d) = r
                .name
                .split("(d")
                .nth(1)
                .and_then(|x| x.trim_end_matches(')').parse::<u32>().ok())
            {
                e += &format!(", die: {d}");
            }
        }
        e += "}";
        res.push(format!("  {}: {e}\n", r.id));
    }
    for (i, n) in g.slots.iter().enumerate() {
        res.push(format!(
            "  spell-slot-{}: {{max: {n}, recharge: long}}\n",
            i + 1
        ));
    }
    if let Some((n, l)) = g.pact {
        res.push(format!(
            "  spell-slot-{l}: {{max: {n}, recharge: short, notes: \"pact magic\"}}\n"
        ));
    }
    if !res.is_empty() {
        y += "resources:\n";
        for r in res {
            y += &r;
        }
    }
    y += "attacks:\n";
    for a in &g.attacks {
        y += &format!(
            "  - {{id: {}, name: {}, kind: {}, ability: {}, to_hit: {}, damage: [{{dice: \"{}\", type: {}}}]",
            a.id,
            yaml_str(&a.name),
            a.kind,
            a.ability,
            a.to_hit,
            a.dice,
            a.dtype
        );
        if let Some(r) = a.reach {
            y += &format!(", reach: {r}");
        }
        if let Some([n, l]) = a.range {
            y += &format!(", range: [{n}, {l}]");
        }
        if !a.properties.is_empty() {
            y += &format!(", properties: [{}]", a.properties.join(", "));
        }
        if let Some(m) = &a.mastery {
            y += &format!(", mastery: {m}");
        }
        y += "}\n";
    }
    let acts: Vec<_> = g.refs.iter().filter(|r| r.2).collect();
    let feats: Vec<_> = g.refs.iter().filter(|r| !r.2).collect();
    for (key, list) in [("actions", acts), ("features", feats)] {
        if list.is_empty() && !(key == "actions" && !spell_refs.is_empty()) {
            continue;
        }
        y += &format!("{key}:\n");
        for (r, p, _) in list {
            match p {
                Some(p) => y += &format!("  - {{ref: {r}, params: {p}}}\n"),
                None => y += &format!("  - {{ref: {r}}}\n"),
            }
        }
        if key == "actions" {
            // Structured spell lists (v1.6 T3) become spell action refs.
            y += spell_refs;
        }
    }
    y
}

/// Combat-yaml ref lines for the structured spell lists (v1.6 T3): the
/// castable set per mode, sorted by level then id, with the pact-slot /
/// arcanum cost overrides (docs/SPELLCASTING.md §4.2/§3.10). Empty for the
/// free-text-only legacy input (the lists are the only source of refs).
fn spell_refs_yaml(
    c: &Creation,
    g: &crate::classdata::Generated,
    book: &crate::classdata::Book,
) -> String {
    let Some(lists) = &c.spell_lists else {
        return String::new();
    };
    let universe = c
        .class
        .as_deref()
        .and_then(|cls| book.class(cls))
        .map(|cd| {
            crate::classdata::spell_universe(
                book,
                cd,
                c.subclass.as_deref(),
                c.level.max(1),
                lists.terrain.as_deref(),
            )
        })
        .unwrap_or_default();
    let is_arcanum = |id: &str| lists.arcanum.iter().any(|s| s == id);
    let mut lines: Vec<String> = crate::charsheet::castable_ids(lists)
        .iter()
        .map(|id| {
            let level = universe.get(id).copied().unwrap_or(0);
            let cost = crate::charsheet::spell_ref_cost(id, level, is_arcanum(id), g.pact);
            crate::charsheet::cost_ref_line(id, &cost)
        })
        .collect();
    lines.push(String::new());
    lines.join("\n")
}
