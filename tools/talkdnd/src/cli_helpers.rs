//! CLI helper routines for save creation, character creation, NPCs, data lookup, and formatting.

use crate::cli_defs::{ChargenCmd, DataCmd, NpcCmd};
use crate::{
    chargen, charsheet, check, classdata, data, library, migrate, npc, options, progress, rolls,
    save, update,
};
use anyhow::{bail, Context, Result};
use chargen::Creation;
use combat_sim::content::loader::Ruleset;
use combat_sim::dice::DiceRng;
use combat_sim::fsutil::atomic_write;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};

pub(crate) fn print_book_scan(records: &[library::BookRecord]) {
    if records.is_empty() {
        println!("书库识别：Rules/2014/ 与 Rules/2024/ 里还没有可识别的书");
    }
    for r in records {
        let what = match r.status {
            library::BookStatus::Identified => format!(
                "已识别 {} {}",
                r.edition.as_deref().unwrap_or("?"),
                library::book_label(r.book.as_deref().unwrap_or(""))
            ),
            library::BookStatus::Ambiguous => format!(
                "无法确定：可选 {}；运行 `talkdnd library choose <source> --edition <2014|2024> --kind <phb|dmg|mm>`",
                r.candidates.join("、")
            ),
            library::BookStatus::Unknown => format!(
                "无法识别（可选 {}；运行 `talkdnd library choose <source> --edition <2014|2024> --kind <phb|dmg|mm>`）",
                r.candidates.join("、")
            ),
            library::BookStatus::SrdOnly => "SRD（不解锁完整书）".to_string(),
            library::BookStatus::MissingIndex => {
                "有 PDF，但还没有转换索引，或索引缺少 PDF".to_string()
            }
        };
        println!("- {what} — `{}`（{}）", r.source, r.evidence);
    }
    println!(
        "完整书内容包：运行 `talkdnd library packs` 查看状态；`talkdnd start` 更新存档内容源。"
    );
}

pub(crate) fn rel(root: &Path, p: &Path) -> String {
    p.strip_prefix(root)
        .unwrap_or(p)
        .to_string_lossy()
        .replace('\\', "/")
}

pub(crate) fn check_ruleset(r: &str) -> Result<Ruleset> {
    Ruleset::parse(r)
}

pub(crate) fn deviation_input(
    scope: Option<u32>,
    ratio: Option<u32>,
) -> Result<migrate::Deviation> {
    let interactive = std::io::stdin().is_terminal();
    if !interactive {
        if scope.is_none() {
            let d = migrate::Deviation::new(Some(0), ratio)?;
            println!("剧本偏离度：未指定（非交互），使用默认 {}", d.describe());
            return Ok(d);
        }
        return migrate::Deviation::new(scope, ratio);
    }
    // Interactive: ask for whatever is missing, one question at a time.
    let scope = match scope {
        Some(s) => s,
        None => {
            println!("剧本偏离度（开档后锁定，不能修改）：");
            println!("  0 = 不偏离：只补必要空白（给未命名 NPC 起名、对白措辞、场景描述）");
            println!("  1 = 次要原创：遭遇、NPC、物品、地点；稀有度上限 uncommon");
            println!("  2 = 完整支线：在 1 的基础上可加支线；稀有度上限 rare");
            println!("  3 及以上暂未开放。");
            prompt_scope()?
        }
    };
    if scope > 2 || scope == 0 {
        return migrate::Deviation::new(Some(scope), ratio);
    }
    let ratio = match ratio {
        Some(r) => r,
        None => prompt_ratio()?,
    };
    migrate::Deviation::new(Some(scope), Some(ratio))
}

pub(crate) fn prompt_scope() -> Result<u32> {
    use std::io::Write;
    loop {
        print!("选择 scope（0/1/2）：");
        std::io::stdout().flush()?;
        let line = read_prompt_line()?;
        match line.trim().parse::<u32>() {
            Ok(n) if n <= 2 => return Ok(n),
            Ok(n) => println!("scope {n} 暂未开放（scope 3 及以上不支持），请输入 0、1 或 2"),
            Err(_) => println!("请输入 0、1 或 2"),
        }
    }
}

pub(crate) fn prompt_ratio() -> Result<u32> {
    use std::io::Write;
    loop {
        print!(
            "原创比例上限（{} 到 {} 的整数百分比，例如 15）：",
            migrate::Deviation::MIN_RATIO,
            migrate::Deviation::MAX_RATIO
        );
        std::io::stdout().flush()?;
        let line = read_prompt_line()?;
        match line.trim().parse::<u32>() {
            Ok(n)
                if (migrate::Deviation::MIN_RATIO..=migrate::Deviation::MAX_RATIO).contains(&n) =>
            {
                return Ok(n)
            }
            _ => println!(
                "必须是 {} 到 {} 的整数",
                migrate::Deviation::MIN_RATIO,
                migrate::Deviation::MAX_RATIO
            ),
        }
    }
}

pub(crate) fn read_prompt_line() -> Result<String> {
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line)? == 0 {
        bail!("没有读到输入；非交互环境请用 --scope 和 --ratio");
    }
    Ok(line)
}

pub(crate) fn new_save(
    root: &Path,
    ruleset: Option<String>,
    adventure: Option<String>,
    date: Option<String>,
    scope: Option<u32>,
    ratio: Option<u32>,
) -> Result<PathBuf> {
    let chosen = ruleset.as_deref().map(check_ruleset).transpose()?;
    let manifest_ruleset = chosen.unwrap_or(Ruleset::FivePointFiveESrd);
    let deviation = deviation_input(scope, ratio)?;
    let date = date.unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
    if !save::is_slot_name(&format!("{date}-01")) {
        bail!("date must be YYYY-MM-DD");
    }
    let slot = save::next_slot_name(root, &date)?;
    let dir = root.join("Saves").join(&slot);
    for d in ["Characters", "NPCs", "Sessions", "combat"] {
        fs::create_dir_all(dir.join(d))?;
    }
    let rs = manifest_ruleset.value();
    let adv_slug = adventure
        .as_deref()
        .map(|a| library::adventure_folder_name(root, a));
    let adv_line = match &adv_slug {
        Some(a) => {
            fs::create_dir_all(root.join("Adventures").join(a).join("combat"))?;
            format!("adventures: [../../../Adventures/{a}/combat]\n")
        }
        None => "adventures: []\n".into(),
    };
    let campaign = format!(
        "# combat-sim campaign manifest for save {slot} (paths relative to this file)\nname: \"TalkDND {slot}\"\nlibrary: [../../../Rules/combat]\n{adv_line}characters: [../Characters, ../NPCs]\nstate_dir: .\nparty: []\nruleset: \"{rs}\"   # 5.5e-full | 5e-full | 5.5e-srd | 5e-srd\n"
    );
    atomic_write(dir.join("combat/campaign.yaml"), campaign.as_bytes())?;
    atomic_write(dir.join("canon.md"), "# 即兴定论（公开）\n\n".as_bytes())?;
    atomic_write(
        dir.join("dm-secrets.md"),
        "# DM 秘密（只给 DM）\n\n".as_bytes(),
    )?;
    let setup = format!(
        "# {slot} 第 0 节：建卡\n\n- [{}] 新存档，规则 {}\n- 剧本偏离度：{}（开档后锁定）\n",
        chrono::Local::now().format("%H:%M"),
        chosen.map(Ruleset::display).unwrap_or("待定"),
        deviation.describe()
    );
    atomic_write(
        dir.join(format!("Sessions/{date}-session-00-setup.md")),
        setup.as_bytes(),
    )?;
    let c = Creation {
        ruleset: chosen.map(|ruleset| ruleset.value().to_string()),
        adventure,
        level: 1,
        ..Default::default()
    };
    chargen::store(&dir, &c)?;
    migrate::init_with_deviation(&dir, &deviation)?;
    println!("created Saves/{slot}");
    println!(
        "剧本偏离度：{}（开档后锁定，不能修改）",
        deviation.describe()
    );
    for line in update::sync_defaults(root)? {
        println!("{line}");
    }
    print_next(&c);
    Ok(dir)
}

pub(crate) fn print_next(c: &Creation) {
    match c.next_step() {
        Some((step, label)) => println!(
            "next step: {step} — {label}  (ask the player, then record it; do not choose for them)"
        ),
        None => println!("character creation complete"),
    }
}

pub(crate) fn set_campaign_line(save: &Path, key: &str, value: &str) -> Result<()> {
    // Any manifest write is also the moment an old ruleset value moves to the
    // canonical one. A direct ruleset write already supplies the new value.
    if key != "ruleset" {
        save::migrate_ruleset(save)?;
    }
    let p = save.join("combat/campaign.yaml");
    let text = fs::read_to_string(&p)?;
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|l| {
            if l.starts_with(&format!("{key}:")) {
                found = true;
                format!("{key}: {value}")
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        out.push(format!("{key}: {value}"));
    }
    atomic_write(&p, (out.join("\n") + "\n").as_bytes())?;
    Ok(())
}

pub(crate) fn add_to_party(save: &Path, id: &str) -> Result<()> {
    let p = save.join("combat/campaign.yaml");
    let text = fs::read_to_string(&p).unwrap_or_default();
    let line = text
        .lines()
        .find(|l| l.starts_with("party:"))
        .unwrap_or("party: []");
    let inner = line["party:".len()..]
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .trim_matches(['[', ']']);
    let mut ids: Vec<String> = inner
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if !ids.iter().any(|x| x == id) {
        ids.push(id.to_string());
    }
    set_campaign_line(save, "party", &format!("[{}]", ids.join(", ")))
}

/// Whether the ledger already has a purse for this character id. Used as the
/// ledger-side check for once-only starting gold (#465), so a save whose draft
/// flags were lost still does not pay the same character twice.
pub(crate) fn purse_entry_exists(save: &Path, id: &str) -> Result<bool> {
    Ok(progress::Progress::load(save)?.purses.contains_key(id))
}

pub(crate) fn log_rolls(save: &Path, who: &str, texts: &[String], seeded: bool) -> Result<()> {
    if let Some(log) = save::latest_log(save) {
        let tag = if seeded { " (seeded test roll)" } else { "" };
        save::append(
            &log,
            &format!(
                "- [{}] {who} 属性掷骰 6×4d6dl1{tag}：{}",
                chrono::Local::now().format("%H:%M"),
                texts.join("  ")
            ),
        )?;
    }
    Ok(())
}

pub(crate) fn chargen_cmd(
    save: &Path,
    cmd: ChargenCmd,
    rng: &mut dyn DiceRng,
    seeded: bool,
) -> Result<()> {
    let mut c = chargen::load(save)?;
    let sheet_ready = |c: &chargen::Creation| {
        c.draft_id()
            .is_some_and(|id| save.join("Characters").join(format!("{id}.md")).is_file())
    };
    match cmd {
        ChargenCmd::Status => {
            for (step, label) in chargen::STEPS {
                println!(
                    "[{}] {step:<10} {label}",
                    if c.done(step) { "x" } else { " " }
                );
            }
            println!("{}", serde_json::to_string_pretty(&c)?);
            print_next(&c);
            return Ok(());
        }
        ChargenCmd::Roll => {
            if c.method.as_deref() == Some("roll") && !c.pool.is_empty() {
                bail!("already rolled {:?}; rolls are final (no rerolls)", c.pool);
            }
            let (pool, texts) = chargen::roll_pool(rng)?;
            log_rolls(save, "PC", &texts, seeded)?;
            rolls::append(
                save,
                "PC",
                "属性生成（6×4d6dl1）",
                &texts.join("  "),
                seeded,
            )?;
            for t in &texts {
                println!("{t}");
            }
            println!("pool: {pool:?} — the player assigns these with `chargen assign`");
            c.method = Some("roll".into());
            c.pool = pool;
            c.scores.clear();
        }
        ChargenCmd::Array => {
            if c.method.as_deref() == Some("roll") && !c.pool.is_empty() {
                bail!("scores were already rolled; rolls are final");
            }
            c.method = Some("array".into());
            c.pool = data::STANDARD_ARRAY.to_vec();
            c.scores.clear();
            println!(
                "pool: {:?} — the player assigns these with `chargen assign`",
                c.pool
            );
        }
        ChargenCmd::Pointbuy { scores } => {
            if c.method.as_deref() == Some("roll") && !c.pool.is_empty() {
                bail!("scores were already rolled; rolls are final");
            }
            c.method = Some("pointbuy".into());
            c.pool.clear();
            if !scores.is_empty() {
                let m = chargen::parse_abilities(&scores)?;
                if m.len() != 6 {
                    bail!("give all six abilities");
                }
                c.scores = m;
            }
        }
        ChargenCmd::Assign { scores } => {
            let m = chargen::parse_abilities(&scores)?;
            if m.len() != 6 {
                bail!("give all six abilities");
            }
            c.scores = m;
        }
        ChargenCmd::Asi { values } => {
            if values.len() == 1 && values[0] == "none" {
                c.asi.clear();
            } else {
                c.asi = chargen::parse_abilities(&values)?;
            }
            c.asi_done = true;
        }
        ChargenCmd::Set { field, value } => {
            let v = value.join(" ").trim().to_string();
            let before = c.clone();
            let list = || {
                v.split([',', ' '])
                    .map(|s| s.trim().to_lowercase())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            };
            match field.as_str() {
                "ruleset" => {
                    let parsed = check_ruleset(&v)?;
                    set_campaign_line(
                        save,
                        "ruleset",
                        &format!(
                            "\"{}\"   # 5.5e-full | 5e-full | 5.5e-srd | 5e-srd",
                            parsed.value()
                        ),
                    )?;
                    c.ruleset = Some(parsed.value().to_string());
                }
                "adventure" => {
                    // "none"/empty is a real answer: the table plays without a
                    // book. Creating a ghost `Adventures/none/` folder made the
                    // digest advertise a book that does not exist.
                    if v.is_empty() || v.eq_ignore_ascii_case("none") || v == "无" {
                        c.adventure = None;
                        c.adventure_none = true;
                        set_campaign_line(save, "adventures", "[]")?;
                        println!(
                            "本档不使用冒险书：未创建 Adventures/ 目录，`talkdnd start` 摘要不会再出现冒险书一节；无冒险时 `adventure section` 不可用。之后想用冒险书，把 PDF 放进 Adventures/ 后执行 `chargen set adventure \"<书名>\"`。"
                        );
                    } else {
                        let mut s = chargen::slug(&v);
                        if let Some(root) = save.parent().and_then(|p| p.parent()) {
                            s = library::adventure_folder_name(root, &v);
                            let book_dir = root.join("Adventures").join(&s);
                            let existed = book_dir.exists();
                            fs::create_dir_all(book_dir.join("combat"))?;
                            if !existed {
                                println!(
                                    "新建了空书夹 Adventures/{s}/：把这本书的 PDF 放进 Adventures/ 后 `talkdnd start` 会自动整理；没有这本书请改用 `chargen set adventure none`。"
                                );
                            }
                        }
                        set_campaign_line(
                            save,
                            "adventures",
                            &format!("[../../../Adventures/{s}/combat]"),
                        )?;
                        c.adventure = Some(v);
                        c.adventure_none = false;
                    }
                }
                "species" | "race" => c.species = Some(chargen::slug(&v)),
                "class" => {
                    c.class = Some(chargen::slug(&v));
                    // v1.6 T3: the spell lists follow the class once it exists.
                    if c.spells_done {
                        let book =
                            classdata::Book::load(c.rs(), save.parent().and_then(|p| p.parent()))
                                .ok();
                        c.spell_lists = chargen::spell_lists_from_text(&c, book.as_ref());
                    }
                }
                "subclass" => {
                    c.subclass = Some(chargen::slug(&v));
                    // v1.6 T3: subclass grants widen the spell universe.
                    if c.spells_done {
                        let book =
                            classdata::Book::load(c.rs(), save.parent().and_then(|p| p.parent()))
                                .ok();
                        c.spell_lists = chargen::spell_lists_from_text(&c, book.as_ref());
                    }
                }
                "masteries" => c.masteries = list().iter().map(|s| chargen::slug(s)).collect(),
                "background" => c.background = Some(chargen::slug(&v)),
                "skills" => c.skills = list(),
                "background-skills" => c.background_skills = list(),
                "armor" => c.armor = Some(chargen::slug(&v)),
                "shield" => c.shield = matches!(v.as_str(), "yes" | "true" | "1" | "y"),
                "equipment" => {
                    c.equipment = v
                        .split([',', ';'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                }
                "spells" => {
                    c.spells = if v == "none" {
                        Vec::new()
                    } else {
                        v.split([',', ';'])
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .collect()
                    };
                    c.spells_done = true;
                    // v1.6 T3: fill the structured lists from the free text
                    // (precise D-9 mapping; unmatched names go to legacy).
                    let book =
                        classdata::Book::load(c.rs(), save.parent().and_then(|p| p.parent())).ok();
                    c.spell_lists = chargen::spell_lists_from_text(&c, book.as_ref());
                }
                "name" => c.name = Some(v),
                "personality" | "traits" => c.personality = Some(v),
                "ideals" => c.ideals = Some(v),
                "bonds" => c.bonds = Some(v),
                "flaws" => c.flaws = Some(v),
                "alignment" => c.alignment = Some(v),
                "fighting-style" | "style" => {
                    let id = chargen::slug(&v);
                    match options::style(&id) {
                        Some(s) => println!("{}（{}）：{}", s.zh, s.name, s.effect),
                        None => {
                            println!("warning: `{id}` is not in the data; the DM rules its effect")
                        }
                    }
                    c.fighting_style = Some(id);
                }
                "feats" => {
                    c.feats = v
                        .split([',', ';'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                }
                "languages" => {
                    c.languages = v
                        .split([',', ';'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty() && s != "none")
                        .collect();
                    c.proficiencies_done = true;
                }
                "tools" => {
                    c.tools = v
                        .split([',', ';'])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty() && s != "none")
                        .collect();
                    c.proficiencies_done = true;
                }
                "class-equipment" => {
                    let cls = c.class.clone().context("set class first")?;
                    let r = options::class_equipment(c.rs(), &cls, &v, rng)?;
                    if let Some(t) = &r.roll {
                        println!("starting gold: {t}");
                        rolls::append(save, "PC", "起始金币", t, seeded)?;
                        if let Some(log) = save::latest_log(save) {
                            save::append(
                                &log,
                                &format!(
                                    "- [{}] PC 起始金币掷骰{}：{t}",
                                    chrono::Local::now().format("%H:%M"),
                                    if seeded { " (seeded test roll)" } else { "" }
                                ),
                            )?;
                        }
                    }
                    println!(
                        "class equipment: {}{}",
                        if r.items.is_empty() {
                            "—".into()
                        } else {
                            r.items.join(", ")
                        },
                        if r.gold > 0 {
                            format!(" + {} gp", r.gold)
                        } else {
                            String::new()
                        }
                    );
                    c.class_equipment = Some(v);
                    c.class_items = r.items;
                    c.class_gold = r.gold;
                }
                "background-equipment" => {
                    let book =
                        classdata::Book::load(c.rs(), save.parent().and_then(|p| p.parent())).ok();
                    let bg = c
                        .background_def(book.as_ref())
                        .context("set background first (`chargen set background <id>`)")?;
                    let choice = if v.is_empty() { None } else { Some(v.as_str()) };
                    // A background with A/B options must not be recorded as an
                    // empty pack: `background_pack` used to swallow the
                    // "choose an option" error and print "+ 0 gp" while marking
                    // the step done.
                    let r = options::background_equipment(&bg, choice)?;
                    c.background_equipment = choice.map(str::to_uppercase);
                    let items = if r.items.is_empty() {
                        "—".to_string()
                    } else {
                        r.items.join(", ")
                    };
                    if r.gold > 0 {
                        println!("background equipment: {items} + {} gp", r.gold);
                    } else {
                        println!("background equipment: {items}");
                    }
                }
                "level" => {
                    c.level = v.parse().context("level must be a number")?;
                    c.level_done = true;
                }
                other => bail!("unknown field `{other}`"),
            }
            // The save has one draft that is reused for the next character.
            // After a confirmation, a `set` that changes a field looks like it
            // edited the confirmed character, but only this draft changes.
            if c != before && c.confirmed_for.is_some() && c.confirmed_for_current() {
                let id = c.confirmed_for.clone().unwrap_or_default();
                println!(
                    "注意：建卡草稿已为角色 {id} 确认；本次 `set {field}` 只改动建卡草稿，不会改动已确认角色 {id} 的角色卡。角色数据请用 `talkdnd char {id} …`；要建下一名角色，继续用 `chargen set name \"<新名字>\"` 覆盖字段。"
                );
                if field == "subclass" {
                    println!(
                        "提示：已确认角色请用 `talkdnd char {id} set subclass <子职 id>` 设置子职（会自动同步已解锁的子职特性与职业派生资源）。"
                    );
                }
            }
        }
        ChargenCmd::Validate => {
            let r = chargen::validate_with(&c, sheet_ready(&c));
            report(&c, &r);
            if !r.errors.is_empty() {
                bail!("{} error(s)", r.errors.len());
            }
            return Ok(());
        }
        ChargenCmd::Sheet { player, overwrite } => {
            let r = chargen::validate_with(&c, sheet_ready(&c));
            report(&c, &r);
            if !r.errors.is_empty() {
                bail!("fix {} error(s) before writing the sheet", r.errors.len());
            }
            let root = save.parent().and_then(|p| p.parent());
            let book = classdata::Book::load(c.rs(), root)?;
            let (id, md) = chargen::sheet_with(&c, &player, &book, root)?;
            for w in classdata::generate(&c, &book, root).warnings {
                println!("warning: {w}");
            }
            if !chargen::valid_id(&id) {
                bail!("character name must give an id of lowercase letters, digits and hyphens (got `{id}`)");
            }
            let file = save.join("Characters").join(format!("{id}.md"));
            // #465: the save has one shared draft, so reusing a name by accident
            // used to replace a confirmed character's sheet without a word.
            let replacing = file.is_file();
            if replacing && !overwrite {
                bail!(
                    "Characters/{id}.md already exists — another character probably uses that name. \
Set a different name (`chargen set name \"<name>\"`), or run `chargen sheet --overwrite` if this is really the same character. Nothing was written."
                );
            }
            atomic_write(&file, md.as_bytes())?;
            add_to_party(save, &id)?;
            charsheet::from_chargen(save, &c, &book, &file)?;
            if replacing {
                println!("overwrote Characters/{id}.md (--overwrite)");
            }
            println!("wrote Characters/{id}.md; show it to the player, then `chargen confirm`");
            return Ok(());
        }
        ChargenCmd::Confirm => {
            let r = chargen::validate_with(&c, sheet_ready(&c));
            if !r.errors.is_empty() {
                report(&c, &r);
                bail!("cannot confirm with errors");
            }
            let id = chargen::slug(c.name.as_deref().unwrap_or_default());
            if c.name.is_none() || !save.join("Characters").join(format!("{id}.md")).is_file() {
                bail!("write the sheet first (`chargen sheet`)");
            }
            c.mark_confirmed();
            // #465: once-only starting gold belongs to the character, not to the
            // save's single draft — a second PC is paid too, while the same
            // character confirming again is not paid twice. The draft field is
            // the record; the purse entry is the ledger-side cross-check.
            if c.gold_granted_for_current() || purse_entry_exists(save, &id)? {
                println!("starting gold for {id} is already in the purse; not granted again");
            } else {
                let root = save.parent().and_then(|p| p.parent());
                let book = classdata::Book::load(c.rs(), root)?;
                let gold = c.class_gold + c.background_pack(Some(&book)).gold;
                if gold > 0 {
                    for l in progress::loot(
                        save,
                        progress::LootOp::Add {
                            to: &id,
                            cp: gold * 100,
                            items: &[],
                        },
                        Some(&format!("{} 起始金币", c.name.clone().unwrap_or_default())),
                    )? {
                        println!("{l}");
                    }
                }
            }
            c.mark_gold_granted();
            let root = save.parent().and_then(|p| p.parent());
            if let Ok(book) = classdata::Book::load(c.rs(), root) {
                if let Ok((cf, _)) = charsheet::load(save, &id, &book) {
                    if let Some(sp) = &cf.spells {
                        if matches!(sp.mode.as_str(), "prepared" | "spellbook")
                            && sp.prepared.is_empty()
                        {
                            println!(
                                "下一步：施法职业准备与同步法术 → `talkdnd char {id} prepare <法术>` 后执行 `talkdnd char {id} spells sync`"
                            );
                        }
                    }
                }
            }
        }
    }
    chargen::store(save, &c)?;
    let r = chargen::validate_with(&c, sheet_ready(&c));
    for w in &r.errors {
        println!("error: {w}");
    }
    print_next(&c);
    Ok(())
}

pub(crate) fn report(c: &Creation, r: &chargen::Report) {
    let s = c.final_scores();
    println!(
        "{} | HP {} AC {} prof +{}",
        data::ABILITIES
            .iter()
            .map(|a| format!("{a} {}", s[*a]))
            .collect::<Vec<_>>()
            .join(" "),
        c.hp().map(|h| h.to_string()).unwrap_or("?".into()),
        c.ac(),
        data::prof_bonus(c.level)
    );
    for e in &r.errors {
        println!("error: {e}");
    }
    for w in &r.warnings {
        println!("warning: {w}");
    }
    println!(
        "{} error(s), {} warning(s)",
        r.errors.len(),
        r.warnings.len()
    );
}

pub(crate) fn npc_cmd(
    root: &Path,
    slot: Option<&str>,
    cmd: NpcCmd,
    rng: &mut dyn DiceRng,
    seeded: bool,
) -> Result<()> {
    let save = save::resolve_slot(root, slot).ok();
    match cmd {
        NpcCmd::Random {
            ruleset,
            level,
            count,
        } => {
            let parsed = match (ruleset, &save) {
                (Some(r), _) => check_ruleset(&r)?,
                (None, Some(s)) => save::ruleset(s)?,
                (None, None) => Ruleset::FivePointFiveESrd,
            };
            let rs = parsed.edition().to_string();
            let level = level
                .or_else(|| {
                    save.as_ref()
                        .and_then(|s| chargen::load(s).ok())
                        .map(|c| c.level)
                })
                .unwrap_or(1);
            if !(1..=20).contains(&level) {
                bail!("level must be 1..20, got {level}");
            }
            let drafts = save.as_ref().map(|s| s.join("npc-drafts"));
            let mut start_n = 1;
            if let Some(d) = &drafts {
                fs::create_dir_all(d)?;
                while d.join(format!("{start_n}.json")).exists() {
                    start_n += 1;
                }
            }
            let book = classdata::Book::load(&rs, Some(root))?;
            for i in 0..count {
                let n = npc::random(&rs, level, &book, rng)?;
                let num = start_n + i;
                println!("draft {num}: {}", npc::summary(&n));
                if let (Some(d), Some(s)) = (&drafts, &save) {
                    let draft = serde_json::to_string_pretty(&n.creation)?;
                    atomic_write(d.join(format!("{num}.json")), draft.as_bytes())?;
                    log_rolls(s, &format!("同伴草稿 {num}"), &n.roll_texts, seeded)?;
                    rolls::append(
                        s,
                        &format!("同伴草稿 {num}"),
                        "属性生成",
                        &n.roll_texts.join("  "),
                        seeded,
                    )?;
                }
            }
            println!("show these to the player; after they confirm, add name/personality with `companion sheet <draft> --name ...`");
        }
        NpcCmd::Sheet {
            draft,
            name,
            personality,
        } => {
            let s = save.context("no save")?;
            let p = s.join("npc-drafts").join(format!("{draft}.json"));
            let mut c: Creation = serde_json::from_str(
                &fs::read_to_string(&p).with_context(|| format!("draft {draft} not found"))?,
            )?;
            c.name = Some(name.clone());
            c.personality = personality;
            c.adventure = chargen::load(&s).ok().and_then(|x| x.adventure);
            let book = classdata::Book::load(c.rs(), Some(root))?;
            let (id, md) = chargen::sheet_with(&c, "DM（同伴，DM 操控）", &book, Some(root))?;
            if !chargen::valid_id(&id) {
                bail!("NPC name must give an id of lowercase letters, digits and hyphens (got `{id}`)");
            }
            let md = md.replacen("kind: pc", "kind: npc", 1);
            let dest = s.join("Characters").join(format!("{id}.md"));
            // Never overwrite a player's character with a companion of the same id.
            let sheets = check::sheets(&s);
            if let Some(other) = sheets.iter().find(|x| x.id == id) {
                if charsheet::controller_for(&s, other) == charsheet::PLAYER {
                    bail!(
                        "`{id}` is already a player's character ({}); pick another companion name",
                        rel(&s, &other.file)
                    );
                }
            }
            fs::create_dir_all(s.join("Characters"))?;
            atomic_write(&dest, md.as_bytes())?;
            add_to_party(&s, &id)?;
            println!(
                "wrote Characters/{id}.md (companion, controller: dm); add backstory and voice to it and Characters/_party.md"
            );
        }
    }
    Ok(())
}

pub(crate) fn data_cmd(root: &Path, cmd: DataCmd) -> Result<()> {
    match cmd {
        DataCmd::Status { ruleset } => {
            let parsed = check_ruleset(&ruleset)?;
            let ruleset = parsed.edition().to_string();
            let b = classdata::Book::load(&ruleset, Some(root))?;
            let md = classdata::md_files(&root.join("Rules").join(&ruleset));
            println!(
                "ruleset {} ({ruleset} data): {} classes (SRD + local)",
                parsed.display(),
                b.classes.len()
            );
            let books = classdata::rulebooks(&root.join("Rules").join(&ruleset));
            if books.is_empty() {
                println!("rules source: SRD only (no full-rulebook Markdown found)");
            } else {
                println!("rules source: FULL RULEBOOKS (local) — read these first; SRD is only a fallback");
                for f in &books {
                    println!(
                        "  book (paged, <a id=\"pN\"></a> = PDF page N): {}",
                        rel(root, f)
                    );
                }
            }
            if classdata::import_stale(root, &ruleset) {
                println!("local import is missing or older than the books: run `talkdnd data import --ruleset {ruleset}` (talkdnd start does it automatically)");
            }
            println!("converted Markdown: {}", md.len());
            for f in &md {
                println!("  {}", rel(root, f));
            }
            println!("local data files: {}", b.local_files.len());
            for f in &b.local_files {
                println!("  {}", rel(root, f));
            }
            if !b.local_ids.is_empty() {
                println!("local entries: {}", b.local_ids.join(", "));
            }
            if md.is_empty() {
                println!("next: {}", classdata::import_hint(Some(root), &ruleset));
            }
        }
        DataCmd::Import { ruleset } => {
            let parsed = check_ruleset(&ruleset)?;
            let ruleset = parsed.edition().to_string();
            let (out, subs, bgs) = classdata::run_import(root, &ruleset)?;
            println!(
                "wrote {} ({subs} non-SRD subclass(es), {bgs} background(s))",
                rel(root, &out)
            );
        }
    }
    Ok(())
}

pub(crate) fn print_options(rs: &str) -> Result<()> {
    let parsed = check_ruleset(rs)?;
    let rs = parsed.edition();
    println!(
        "ruleset {} ({rs} data; SRD options; other books' options are allowed with a warning)",
        parsed.display()
    );
    println!(
        "species: {}",
        data::species_list(rs)
            .iter()
            .map(|s| s.id)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "classes: {}",
        data::CLASSES
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "backgrounds: {}",
        data::background_list(rs)
            .iter()
            .map(|b| b.id)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "skills: {}",
        data::SKILLS
            .iter()
            .map(|s| s.0)
            .collect::<Vec<_>>()
            .join(", ")
    );
    println!(
        "armor: none, {}",
        data::ARMOR
            .iter()
            .map(|a| a.0)
            .collect::<Vec<_>>()
            .join(", ")
    );
    Ok(())
}
