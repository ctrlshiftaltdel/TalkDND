use super::*;
/// Parse "20 arrows" / "2 daggers" into (qty, name).
pub fn parse_item(s: &str) -> Item {
    let s = s.trim();
    let (qty, name) = match s.split_once(' ') {
        Some((n, rest)) if n.parse::<i32>().is_ok() => (n.parse().unwrap_or(1), rest.to_string()),
        _ => (1, s.to_string()),
    };
    let l = name.to_lowercase();
    let ammo = [
        "arrow", "bolt", "bullet", "needle", "dart", "箭", "弩矢", "弹丸",
    ]
    .iter()
    .any(|w| l.contains(w))
        && !l.contains("quiver of");
    Item {
        name,
        qty,
        ammo,
        ..Default::default()
    }
}

const ARMOR_ZH: &[(&str, &str)] = &[
    ("镶钉皮甲", "studded-leather"),
    ("兽皮甲", "hide"),
    ("链甲衫", "chain-shirt"),
    ("半身甲", "half-plate"),
    ("鳞甲", "scale-mail"),
    ("胸甲", "breastplate"),
    ("环甲", "ring-mail"),
    ("链甲", "chain-mail"),
    ("板甲", "plate"),
    ("条板甲", "splint"),
    ("布甲", "padded"),
    ("皮甲", "leather"),
];

/// Armor id of an item name, if it is body armor.
pub fn armor_of(name: &str) -> Option<&'static (&'static str, i32, Option<i32>)> {
    let s = format!("-{}-", crate::chargen::slug(name));
    let mut list: Vec<&(&str, i32, Option<i32>)> = data::ARMOR.iter().collect();
    list.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
    let id = list
        .iter()
        .find(|a| {
            s.contains(&format!("-{}-", a.0)) && !(a.0 == "plate" && s.contains("half-plate"))
        })
        .map(|a| a.0)
        .or_else(|| {
            ARMOR_ZH
                .iter()
                .find(|(z, _)| name.contains(z))
                .map(|(_, id)| *id)
        })?;
    data::ARMOR.iter().find(|a| a.0 == id)
}

pub fn is_shield(name: &str) -> bool {
    let l = name.to_lowercase();
    l.contains("shield") || name.contains('盾')
}

fn text_mentions_armor(t: &str) -> bool {
    t.lines()
        .filter(|l| !l.contains("熟练") && !l.to_lowercase().contains("proficien"))
        .any(|l| {
            armor_of(l).is_some()
                || ["leather armor", "chain mail", "scale mail", "plate armor"]
                    .iter()
                    .any(|w| l.to_lowercase().contains(w))
        })
}

// ---------- combat block emitter (flow maps, as the other tools expect) ----------

fn plain_ok(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ' | '+'))
        && !s.starts_with([' ', '-', '+'])
        && !s.ends_with(' ')
        && !matches!(
            s.to_lowercase().as_str(),
            "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~"
        )
        && s.parse::<f64>().is_err()
}

fn flow(v: &Value) -> String {
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => {
            if plain_ok(s) && !s.contains('+') {
                s.clone()
            } else {
                serde_json::to_string(s).unwrap_or_default()
            }
        }
        Value::Sequence(q) => format!("[{}]", q.iter().map(flow).collect::<Vec<_>>().join(", ")),
        Value::Mapping(m) => format!(
            "{{{}}}",
            m.iter()
                .map(|(k, v)| format!("{}: {}", flow(k), flow(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Value::Tagged(t) => flow(&t.value),
    }
}

pub fn emit_block(v: &Value) -> String {
    let mut out = String::new();
    let Value::Mapping(m) = v else {
        return out;
    };
    for (k, val) in m {
        let key = flow(k);
        match val {
            Value::Sequence(q) if q.iter().any(|x| x.is_mapping()) => {
                out += &format!("{key}:\n");
                for x in q {
                    out += &format!("  - {}\n", flow(x));
                }
            }
            Value::Mapping(inner)
                if key == "resources" && inner.values().all(|x| x.is_mapping()) =>
            {
                out += &format!("{key}:\n");
                for (rk, rv) in inner {
                    out += &format!("  {}: {}\n", flow(rk), flow(rv));
                }
            }
            Value::Sequence(q) if q.is_empty() && key != "todo" => {
                out += &format!("{key}: []\n");
            }
            _ => out += &format!("{key}: {}\n", flow(val)),
        }
    }
    out
}

// ---------- migrate / load / store / render ----------

/// Split a sheet into (body before the generated part, combat block, tail).
pub(super) fn split_md(text: &str) -> (String, Option<Value>, String) {
    if let (Some(b), Some(e)) = (text.find(BEGIN), text.find(END)) {
        let block = crate::start::combat_block(&text[b..e]);
        return (
            text[..b].trim_end().to_string(),
            block,
            text[e + END.len()..].trim().to_string(),
        );
    }
    // Old hand-written or chargen sheet: drop the combat block section.
    let block = crate::start::combat_block(text);
    let Some(fence) = text.find("```combat yaml") else {
        return (text.trim_end().to_string(), block, String::new());
    };
    let head_start = text[..fence]
        .rfind("\n## ")
        .filter(|i| text[*i..fence].contains("combat") || text[*i..fence].contains("战斗数据块"))
        .unwrap_or(fence);
    let after = fence + 3;
    let close = text[after..]
        .find("\n```")
        .map(|i| after + i + 4)
        .unwrap_or(text.len());
    let close = text[close..]
        .find('\n')
        .map(|i| close + i + 1)
        .unwrap_or(text.len());
    let body = text[..head_start].trim_end().to_string();
    let tail = text[close..].trim().to_string();
    (body, block, tail)
}

fn guess_class(block: &Value, body: &str) -> Option<String> {
    let notes = block.get("notes").and_then(|v| v.as_str()).unwrap_or("");
    let hay = format!("{notes}\n{body}").to_lowercase();
    let zh = [
        ("barbarian", "野蛮人"),
        ("bard", "吟游诗人"),
        ("cleric", "牧师"),
        ("druid", "德鲁伊"),
        ("fighter", "战士"),
        ("monk", "武僧"),
        ("paladin", "圣武士"),
        ("ranger", "游侠"),
        ("rogue", "游荡者"),
        ("sorcerer", "术士"),
        ("warlock", "邪术师"),
        ("wizard", "法师"),
    ];
    for (en, z) in zh {
        if hay.contains(en) || hay.contains(z) {
            return Some(en.to_string());
        }
    }
    None
}

/// Build the structured file from an existing Markdown sheet. Nothing is
/// lost: the prose body is kept and rendered above the generated part.
pub fn migrate(save_dir: &Path, sheet: &check::Sheet, book: &Book) -> Result<CharFile> {
    if !crate::chargen::valid_id(&sheet.id) {
        bail!(
            "invalid character id `{}` in {}; use lowercase letters, digits and hyphens",
            sheet.id,
            sheet.file.display()
        );
    }
    let text = fs::read_to_string(&sheet.file)?;
    let (body, block, tail) = split_md(&text);
    let block = block.context("sheet has no ```combat yaml``` block")?;
    let rel = sheet
        .file
        .strip_prefix(save_dir)
        .unwrap_or(&sheet.file)
        .to_string_lossy()
        .replace('\\', "/");
    let mut cf = CharFile {
        version: 1,
        id: sheet.id.clone(),
        name: sheet.name.clone(),
        controller: Some(infer_controller(&rel, &block).to_string()),
        file: rel,
        ruleset: save::edition(save_dir)?,
        ac_base: get_i(&block, "ac").unwrap_or(10) as i32,
        ac_base_armored: text_mentions_armor(&body),
        body_md: body.clone(),
        tail_md: tail,
        combat: block.clone(),
        weapon_prof: vec!["simple".into(), "martial".into()],
        ..Default::default()
    };
    if let Some(c) = guess_class(&block, &body) {
        if let Some(cd) = book.class(&c) {
            if !cd.weapons.is_empty() {
                cf.weapon_prof = cd.weapons.clone();
            }
        }
        cf.info.insert("class".into(), c);
    }
    // Weapons that already have attacks are carried, equipped.
    if let Some(Value::Sequence(atks)) = block.get("attacks") {
        for a in atks {
            let id = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
            if book.weapons.iter().any(|w| w.id == id) && !cf.inventory.iter().any(|i| i.name == id)
            {
                cf.inventory.push(Item {
                    name: id.to_string(),
                    qty: 1,
                    equipped: true,
                    ..Default::default()
                });
            }
        }
    }
    migrate_armor(&mut cf, &body);
    Ok(cf)
}

/// Lines of the old sheet that name worn gear (not proficiency lists or spells).
fn gear_lines(body: &str) -> impl Iterator<Item = &str> {
    body.lines().filter(|l| {
        let low = l.to_lowercase();
        !l.contains("熟练")
            && !low.contains("proficien")
            && !low.contains("spell")
            && !l.contains("法术")
            && !l.contains("护盾术")
    })
}

/// Turn the armor and shield named on an old sheet into equipped items so AC
/// is computed from items. If the items do not explain the sheet's AC, keep
/// the sheet's AC as the base and mark it as already including the style.
pub(super) fn migrate_armor(cf: &mut CharFile, body: &str) {
    let old_ac = cf.ac_base;
    let armor = gear_lines(body).find_map(armor_of);
    let shield = gear_lines(body).any(is_shield);
    let dex = cf.m("dex");
    if let Some((id, base, cap)) = armor {
        let mut expect = base + cap.map_or(dex, |c| dex.min(c));
        if shield {
            expect += 2;
        }
        if old_ac == expect || old_ac == expect + 1 {
            cf.inventory.push(Item {
                name: id.replace('-', " "),
                qty: 1,
                equipped: true,
                ..Default::default()
            });
            if shield {
                cf.inventory.push(Item {
                    name: "shield".into(),
                    qty: 1,
                    equipped: true,
                    ..Default::default()
                });
            }
            cf.ac_base = 10 + dex;
            cf.ac_base_armored = false;
            cf.ac_base_has_style = false;
            cf.ac_base_has_style = false;
            if old_ac == expect + 1 && sheet_mentions_defense(body) {
                cf.fighting_style = Some("defense".into());
            }
            return;
        }
    }
    // Could not explain the AC from items: it stays the base, style included.
    cf.ac_base_has_style = true;
}

fn sheet_mentions_defense(body: &str) -> bool {
    body.lines().any(|l| {
        let low = l.to_lowercase();
        (low.contains("defense") || l.contains("防御"))
            && (low.contains("fighting style") || l.contains("战斗风格"))
    })
}
