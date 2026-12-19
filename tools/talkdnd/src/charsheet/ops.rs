use super::*;
// ---------- commands ----------

#[derive(clap::Args, Clone, Debug, Default)]
pub struct Coins {
    #[arg(long, default_value_t = 0)]
    pub pp: i64,
    #[arg(long, default_value_t = 0)]
    pub gp: i64,
    #[arg(long, default_value_t = 0)]
    pub ep: i64,
    #[arg(long, default_value_t = 0)]
    pub sp: i64,
    #[arg(long, default_value_t = 0)]
    pub cp: i64,
}

#[derive(clap::Subcommand, Clone, Debug)]
pub enum Op {
    /// One-line status (default)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Show,
    /// Create sheets/<id>.yaml from the Markdown sheet (done automatically on first use)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Init,
    /// Take damage (temp HP first): `damage 7`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Damage { amount: i32 },
    /// Regain HP: `heal 5`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Heal { amount: i32 },
    /// Set temporary HP (keeps the higher value): `temp 8`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Temp { amount: i32 },
    /// Spend a resource or spell slot: `use spell-slot-1`, `use slot2`, `use rage`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Use {
        resource: String,
        #[arg(default_value_t = 1)]
        n: i32,
    },
    /// Restore a resource: `restore ki 2`, `restore slot1 all`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Restore {
        resource: String,
        #[arg(default_value = "all")]
        n: String,
    },
    /// `rest short [--hd N]` (spends Hit Dice, rolls logged) or `rest long`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Rest {
        kind: String,
        #[arg(long, default_value_t = 0)]
        hd: u32,
        /// Short rest with mixed Hit Dice (multiclass): choose die size, e.g. `d10` or `d6`.
        #[arg(long)]
        die: Option<String>,
        /// Long rest: confirm the character ate and drank for 2014 exhaustion recovery.
        #[arg(long)]
        food_and_water: bool,
        /// Long rest: deduct 1 ration + 1 water_day per resting member from supplies.yaml if present.
        #[arg(long)]
        consume_supplies: bool,
    },
    /// `condition add poisoned` / `condition remove poisoned`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Condition { action: String, name: String },
    /// Exhaustion: `exhaustion +1`, `exhaustion -1`, `exhaustion 0`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Exhaustion {
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
    /// Heroic Inspiration: `inspiration on|off`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Inspiration { state: String },
    /// Death save at 0 HP: `death-save roll` (d20, logged), `success`, `fail`, `stable`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    DeathSave { result: String },
    /// Coins via the progress.yaml purse: `gold add --gp 5 --sp 3`, `gold spend --gp 2`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Gold {
        action: String,
        #[command(flatten)]
        coins: Coins,
        #[arg(long)]
        reason: Option<String>,
    },
    /// Inventory: `item add "rope (50 ft)" --qty 1`, `item equip longsword`,
    /// `item remove torch --qty 2`, `item attune "ring of protection"`,
    /// `item charge "wand of magic missiles" --qty 2`, `item recharge "wand of magic missiles"`.
    /// Names outside the weapon/armor/common-gear data need `--canon` or
    /// `--original O-xxx` (a registered original item)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Item {
        action: String,
        name: Vec<String>,
        #[arg(long)]
        qty: Option<i32>,
        #[arg(long)]
        equip: bool,
        #[arg(long, allow_hyphen_values = true)]
        bonus: Option<i32>,
        #[arg(long, allow_hyphen_values = true)]
        ac_bonus: Option<i32>,
        #[arg(long)]
        ammo: bool,
        /// Maximum charges for a charged magic item (with `item add`).
        #[arg(long)]
        charges_max: Option<i32>,
        /// Recharge dice expression (e.g. `1d6+1`) for a charged magic item.
        #[arg(long)]
        recharge_dice: Option<String>,
        /// When set, reaching 0 charges rolls d20; on 1 the item breaks.
        #[arg(long)]
        break_on_zero: bool,
        /// The DM checked the book: accept a name that is not in the weapon,
        /// armor or common-gear data
        #[arg(long)]
        canon: bool,
        /// Registered original item (`O-001`); validated against the save's
        /// original ledger
        #[arg(long, conflicts_with = "canon")]
        original: Option<String>,
    },
    /// Ammunition: `ammo arrows -3` (spent) or `ammo arrows +2` (recovered)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Ammo {
        name: String,
        #[arg(allow_hyphen_values = true)]
        delta: i32,
    },
    /// Append a player-visible note
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Note { text: Vec<String> },
    /// Append to the freeform DM notes (only what programs cannot model)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    DmNote { text: Vec<String> },
    /// Sheet choices: fighting-style, background, subclass, feats, languages,
    /// tools, masteries, class, alignment, traits, ideals, bonds, flaws,
    /// appearance, backstory, allies, ac-base
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Set {
        field: String,
        value: Vec<String>,
        /// Multiclass: target class id (required for `set subclass` on multiclass sheets)
        #[arg(long)]
        class: Option<String>,
        /// background: equipment option (2024 A/B)
        #[arg(long)]
        option: Option<String>,
        /// background: don't add starting gold (already in the purse)
        #[arg(long)]
        no_gold: bool,
        /// background: don't add the equipment
        #[arg(long)]
        no_items: bool,
    },
    /// Several changes at once: `batch "damage 7; use slot1; ammo arrows -2"`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Batch { ops: Vec<String> },
    /// Spell lists (v1.6 T3, docs/SPELLCASTING.md §4): `spells` shows them,
    /// `spells --json` is the stable machine view, `spells adopt` maps old
    /// free-text names precisely, `spells sync` rebuilds the combat block's
    /// spell refs from the lists
    ///
    /// 存档启用成长协议后，本命令的写操作在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写目标文件；只读用法仍可用。没有协议文件的存档保持既有行为，不自动初始化。
    Spells {
        /// Stable JSON view (fixed keys, sorted lists); same as `spells show --json`
        #[arg(long)]
        json: bool,
        /// Multiclass: select one casting class's spell list (default: all/only caster)
        #[arg(long, global = true)]
        class: Option<String>,
        #[command(subcommand)]
        cmd: Option<SpellsCmd>,
    },
    /// Class-granted combat refs (actions/features): `features sync` adds any
    /// missing refs; it never removes, moves or overwrites hand-written values
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Features {
        #[command(subcommand)]
        cmd: FeaturesCmd,
    },
    /// Add a prepared spell: `prepare bless` (prepared/spellbook classes)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Prepare {
        spell: String,
        /// Multiclass: target casting class id
        #[arg(long)]
        class: Option<String>,
    },
    /// Remove a prepared spell: `unprepare bless` (`always_prepared` refuses)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Unprepare {
        spell: String,
        /// Multiclass: target casting class id
        #[arg(long)]
        class: Option<String>,
    },
    /// Add a known spell (known classes) or a Mystic Arcanum pick (warlock,
    /// rings 6-9): `learn magic-missile`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Learn {
        spell: String,
        /// Multiclass: target casting class id
        #[arg(long)]
        class: Option<String>,
    },
    /// Copy a spell into the wizard spellbook (costs gold/time; not prepared):
    /// `scribe magic-missile` (override with `--hours N --cost-gp N`)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Scribe {
        spell: String,
        /// Multiclass: target casting class id
        #[arg(long)]
        class: Option<String>,
        #[arg(long)]
        hours: Option<i32>,
        #[arg(long, allow_hyphen_values = true)]
        cost_gp: Option<i64>,
    },
    /// Ritual-cast a spell (validated and logged; no slot spent, no effects):
    /// `ritual detect-magic`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Ritual {
        spell: String,
        /// Multiclass: target casting class id
        #[arg(long)]
        class: Option<String>,
    },
}

/// Subcommands of `talkdnd char <name> features`.
#[derive(clap::Subcommand, Clone, Debug)]
pub enum FeaturesCmd {
    /// Add missing class-granted combat refs (idempotent; never removes or
    /// moves a ref): `features sync`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Sync,
}

/// Subcommands of `talkdnd char <name> spells`.
#[derive(clap::Subcommand, Clone, Debug)]
pub enum SpellsCmd {
    /// Show the lists (default; read-only)
    Show {
        /// Stable JSON view (fixed keys, sorted lists)
        #[arg(long)]
        json: bool,
    },
    /// Adopt free-text names into the lists (D-9: exact id/slug/name match,
    /// no fuzzy matching; unmatched entries stay in `legacy`):
    /// `spells adopt --map "旧名字=magic-missile"`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Adopt {
        /// Map a legacy entry to a spell id: `--map 原名=spell-id` (repeatable)
        #[arg(long = "map")]
        maps: Vec<String>,
    },
    /// Rebuild the combat block's spell refs from the lists (managed set
    /// only; unmanaged refs are kept and logged): `spells sync --dry-run`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Sync {
        /// Print the planned ref changes without writing anything
        #[arg(long)]
        dry_run: bool,
    },
    /// Choose the terrain for a Land subclass's terrain-grouped
    /// always-prepared spells (2014: arctic/coast/…; 2024: arid/polar/…):
    /// `spells terrain arctic`
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Terrain { terrain: String },
}

#[derive(clap::Parser)]
#[command(no_binary_name = true)]
struct OpLine {
    #[command(subcommand)]
    op: Op,
}

/// Split one batch entry into words (double or single quotes group words).
pub fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut q: Option<char> = None;
    let mut any = false;
    for c in s.chars() {
        match (q, c) {
            (Some(x), c) if c == x => q = None,
            (Some(_), c) => cur.push(c),
            (None, '"' | '\'') => {
                q = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if !cur.is_empty() || any {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if !cur.is_empty() || any {
        out.push(cur);
    }
    out
}

pub fn parse_batch(text: &str) -> Result<Vec<Op>> {
    let mut v = Vec::new();
    for part in text
        .split([';', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let w = words(part);
        let line = <OpLine as clap::Parser>::try_parse_from(w).map_err(|e| {
            anyhow!(
                "batch `{part}`: {}",
                e.to_string().lines().next().unwrap_or("")
            )
        })?;
        if matches!(line.op, Op::Batch { .. }) {
            bail!("batch cannot nest");
        }
        v.push(line.op);
    }
    Ok(v)
}

fn resource_id(r: &str) -> String {
    let l = r.trim().to_lowercase().replace(' ', "");
    if let Some(n) = l.strip_prefix("slot") {
        return format!("spell-slot-{n}");
    }
    if let Some(n) = l.strip_prefix("法术位") {
        return format!("spell-slot-{n}");
    }
    if l == "hd" || l == "hitdice" {
        return "hit-dice".into();
    }
    l
}

fn log_line(save_dir: &Path, name: &str, msg: &str) -> Result<()> {
    if let Some(l) = save::latest_log(save_dir) {
        save::append(
            &l,
            &format!(
                "- [{}] 角色 {name}：{msg}",
                chrono::Local::now().format("%H:%M")
            ),
        )?;
    }
    Ok(())
}

fn condition(name: &str) -> Result<combat_sim::state::ActiveCondition> {
    serde_norway::from_str(&format!(
        "condition: {}\nsource: talkdnd char\n",
        serde_json::to_string(&name.trim().to_lowercase())?
    ))
    .map_err(|e| anyhow!("{e}"))
}

/// The campaign's dying conditions from `Rules/combat/common/rules.yaml`.
/// Falls back to `unconscious` when the file or key is absent.
fn dying_conditions(save_dir: &Path) -> Vec<String> {
    let fallback = || vec!["unconscious".to_string()];
    let Some(root) = save_dir.parent().and_then(|p| p.parent()) else {
        return fallback();
    };
    let path = root.join("Rules/combat/common/rules.yaml");
    let Ok(text) = fs::read_to_string(&path) else {
        return fallback();
    };
    let Ok(value) = serde_norway::from_str::<Value>(&text) else {
        return fallback();
    };
    let Some(rules) = value.get("rules") else {
        return fallback();
    };
    match rules.get("dying_conditions") {
        Some(Value::Sequence(items)) => items
            .iter()
            .filter_map(|item| item.as_str())
            .map(|name| name.trim().to_lowercase())
            .filter(|name| !name.is_empty())
            .collect(),
        _ => fallback(),
    }
}

/// The save's merged prone condition id, when its rules configure one.
/// A missing/unreadable manifest or content is a no-op: a rest must not fail
/// because the combat content cannot be loaded.
fn prone_condition(save_dir: &Path) -> Option<String> {
    combat_sim::content::ContentSources {
        campaign: Some(save_dir.join("combat").join("campaign.yaml")),
        ..Default::default()
    }
    .load()
    .ok()?
    .rules
    .combat_actions?
    .shove?
    .prone_condition
}

/// Keep the party-state conditions in step with HP: dying conditions at 0 HP,
/// none (and fresh death saves) above 0.
fn sync_hp_conditions(m: &mut Member, dying: &[String]) -> Result<()> {
    if m.hp > 0 {
        m.conditions.retain(|active| {
            !dying
                .iter()
                .any(|name| active.condition.eq_ignore_ascii_case(name))
        });
        m.death_saves = Default::default();
    } else {
        for name in dying {
            if !m
                .conditions
                .iter()
                .any(|active| active.condition.eq_ignore_ascii_case(name))
            {
                m.conditions.push(condition(name)?);
            }
        }
    }
    Ok(())
}

/// Apply a background from SRD or the local book import: feature/feat,
/// tools, languages, equipment items and gold.
fn apply_background(
    save_dir: &Path,
    cf: &mut CharFile,
    book: &Book,
    id: &str,
    option: Option<&str>,
    no_gold: bool,
    no_items: bool,
) -> Result<Vec<String>> {
    let sid = crate::chargen::slug(id);
    let bg = options::srd_background(&cf.ruleset, &sid)
        .cloned()
        .or_else(|| book.backgrounds.get(&sid).cloned());
    cf.info.insert("background".into(), sid.clone());
    let mut msgs = vec![format!("背景 {sid}")];
    let Some(bg) = bg else {
        msgs.push(format!(
            "无 `{sid}` 的背景数据（{}）：特性、工具、装备与金币用 `char set features/tools`、`char item add`、`char gold add` 补",
            crate::classdata::import_hint(save_dir.parent().and_then(|p| p.parent()), &cf.ruleset)
        ));
        return Ok(msgs);
    };
    if let Some(f) = &bg.feature {
        let line = format!("背景特性：{f}");
        if !cf.features.contains(&line) {
            cf.features.push(line);
        }
    }
    if let Some(f) = &bg.feat {
        if !cf.feats.contains(f) {
            cf.feats.push(f.clone());
        }
    }
    for t in &bg.tools {
        if !cf.tools.contains(t) {
            cf.tools.push(t.clone());
        }
    }
    if bg.languages > 0 && cf.languages.is_empty() {
        msgs.push(format!(
            "背景给 {} 门自选语言：请玩家选，`char set languages …`",
            bg.languages
        ));
    }
    let r = options::background_equipment(&bg, option)?;
    if !no_items {
        for it in &r.items {
            let mut item = parse_item(it);
            if let Some(i) = cf
                .inventory
                .iter()
                .position(|x| x.name.eq_ignore_ascii_case(&item.name))
            {
                cf.inventory[i].qty += item.qty;
            } else {
                item.equipped = false;
                cf.inventory.push(item);
            }
        }
        if !r.items.is_empty() {
            msgs.push(format!("背景装备：{}", r.items.join("、")));
        }
    }
    if !no_gold && r.gold > 0 {
        crate::progress::loot(
            save_dir,
            crate::progress::LootOp::Add {
                to: &cf.id,
                cp: r.gold * 100,
                items: &[],
            },
            Some(&format!("{} 起始金币（背景 {sid}）", cf.name)),
        )?;
        msgs.push(format!("起始金币 {} gp 入钱袋", r.gold));
    }
    Ok(msgs)
}

fn list(v: &str) -> Vec<String> {
    v.split([',', '，', '、', ';'])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Run one op on a loaded character; returns a short log message ("" = nothing to log).
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(super) fn apply(
    save_dir: &Path,
    cf: &mut CharFile,
    ps: &mut PartyState,
    book: &Book,
    op: Op,
    rng: &mut dyn DiceRng,
    out: &mut Vec<String>,
) -> Result<String> {
    let mut rolls = Vec::new();
    apply_with_rolls(save_dir, cf, ps, book, op, rng, out, &mut rolls)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn apply_with_rolls(
    save_dir: &Path,
    cf: &mut CharFile,
    ps: &mut PartyState,
    book: &Book,
    op: Op,
    rng: &mut dyn DiceRng,
    out: &mut Vec<String>,
    rolls: &mut Vec<(&'static str, String)>,
) -> Result<String> {
    let id = cf.id.clone();
    let dying = dying_conditions(save_dir);
    let m = ps
        .members
        .get_mut(&id)
        .ok_or_else(|| anyhow!("no party state for {id}"))?;
    let msg = match op {
        Op::Show | Op::Init => String::new(),
        Op::Damage { amount } => {
            if amount < 0 {
                bail!("damage must be positive");
            }
            let from_temp = amount.min(m.temp_hp);
            m.temp_hp -= from_temp;
            let rest = amount - from_temp;
            let before = m.hp;
            if before <= 0 && rest > 0 {
                m.death_saves.failures = (m.death_saves.failures + 1).min(3);
                m.death_saves.stable = false;
            }
            m.hp = (m.hp - rest).max(0);
            let massive = before > 0 && rest - before >= m.max_hp;
            if massive || m.death_saves.failures >= 3 {
                m.dead = true;
                m.death_saves.dead = true;
            }
            sync_hp_conditions(m, &dying)?;
            format!(
                "受到 {amount} 伤害{}，HP {before}→{}{}",
                if from_temp > 0 {
                    format!("（临时 HP 吸收 {from_temp}）")
                } else {
                    String::new()
                },
                m.hp,
                if m.dead {
                    "，死亡"
                } else if m.hp == 0 {
                    "，倒地"
                } else {
                    ""
                }
            )
        }
        Op::Heal { amount } => {
            if m.dead {
                bail!("{} is dead", cf.name);
            }
            let before = m.hp;
            m.hp = (m.hp + amount.max(0)).min(m.max_hp);
            if before <= 0 && m.hp > 0 {
                m.death_saves = Default::default();
            }
            sync_hp_conditions(m, &dying)?;
            format!("治疗 {amount}，HP {before}→{}", m.hp)
        }
        Op::Temp { amount } => {
            let before = m.temp_hp;
            m.temp_hp = m.temp_hp.max(amount);
            format!("临时 HP {before}→{}（不叠加，取高）", m.temp_hp)
        }
        Op::Use { resource, n } => {
            let rid = resource_id(&resource);
            let r = m.resources.get_mut(&rid).ok_or_else(|| {
                anyhow!(
                    "{} has no resource `{rid}` (have: {})",
                    cf.name,
                    m_keys(&cf.combat)
                )
            })?;
            if r.current < n {
                bail!("{rid}: only {}/{} left", r.current, r.max);
            }
            r.current -= n;
            format!("消耗 {rid} ×{n}（剩 {}/{}）", r.current, r.max)
        }
        Op::Restore { resource, n } => {
            let rid = resource_id(&resource);
            let r = m
                .resources
                .get_mut(&rid)
                .ok_or_else(|| anyhow!("{} has no resource `{rid}`", cf.name))?;
            let add = if n == "all" || n == "max" {
                r.max
            } else {
                n.parse::<i32>().context("restore N|all")?
            };
            r.current = (r.current + add).min(r.max);
            format!("恢复 {rid}（{}/{}）", r.current, r.max)
        }
        Op::Rest {
            kind,
            hd,
            die,
            food_and_water,
            consume_supplies,
        } => {
            let prone = prone_condition(save_dir);
            let mut log = Vec::new();
            let mixed = mixed_hit_dice_pools(m);
            match kind.as_str() {
                "short" | "短休" => {
                    if food_and_water {
                        bail!("--food-and-water is only for long rests");
                    }
                    if consume_supplies {
                        bail!("--consume-supplies is only for long rests");
                    }
                    if mixed.is_empty() {
                        if let Some(spec) = die.as_deref() {
                            let sides = parse_die_spec(spec)?;
                            if m.hit_die != Some(sides) {
                                bail!(
                                    "{} has no d{sides} Hit Dice (has d{})",
                                    cf.name,
                                    m.hit_die.unwrap_or(0)
                                );
                            }
                        }
                        m.short_rest(hd, prone.as_deref(), rng, &mut log)?;
                        if hd > 0 {
                            for entry in log.iter().filter(|l| l.contains("spends a Hit Die:")) {
                                rolls.push(("短休生命骰", entry.clone()));
                            }
                        }
                    } else if m.dead || hd == 0 {
                        m.short_rest(0, prone.as_deref(), rng, &mut log)?;
                    } else {
                        let (pool_key, sides) = if let Some(spec) = die.as_deref() {
                            let sides = parse_die_spec(spec)?;
                            let key = format!("hit-dice-d{sides}");
                            if !m.resources.contains_key(&key) {
                                let have = mixed
                                    .iter()
                                    .map(|(_, d)| format!("d{d}"))
                                    .collect::<Vec<_>>()
                                    .join(", ");
                                bail!("{} has no d{sides} Hit Dice (have: {have})", cf.name);
                            }
                            (key, sides)
                        } else if mixed.len() == 1 {
                            mixed[0].clone()
                        } else {
                            let have = mixed
                                .iter()
                                .map(|(k, d)| {
                                    let r = &m.resources[k];
                                    format!("d{d} ({}/{})", r.current, r.max)
                                })
                                .collect::<Vec<_>>()
                                .join(", ");
                            bail!(
                                "{} 有多种生命骰（{have}），请用 --die dN 指定（例如 --die d{}）",
                                cf.name,
                                mixed[0].1
                            );
                        };
                        let at_full_hp = m.hp >= m.max_hp;
                        if !at_full_hp {
                            let left = m
                                .resources
                                .get(&pool_key)
                                .map_or(0, |r| r.current.max(0) as u32);
                            if hd > left {
                                bail!("`{}` has only {left} d{sides} Hit Dice left", cf.name);
                            }
                        }
                        m.short_rest(0, prone.as_deref(), rng, &mut log)?;
                        if at_full_hp {
                            log.push(format!("{} is at full HP; no Hit Die spent", cf.name));
                        } else {
                            let before = m.hp;
                            for _ in 0..hd {
                                let roll = rng.roll_die(sides) as i32;
                                let gain = (roll + m.con_mod).max(0);
                                let entry = format!(
                                    "{} spends a Hit Die: d{sides} {roll} {:+} = {gain}",
                                    cf.name, m.con_mod
                                );
                                rolls.push(("短休生命骰", entry.clone()));
                                log.push(entry);
                                m.hp = (m.hp + gain).min(m.max_hp);
                            }
                            if let Some(r) = m.resources.get_mut(&pool_key) {
                                r.current -= hd as i32;
                            }
                            if before <= 0 && m.hp > 0 {
                                m.death_saves = Default::default();
                            }
                            log.push(format!(
                                "{} regains {} HP ({}/{})",
                                cf.name,
                                m.hp - before,
                                m.hp,
                                m.max_hp
                            ));
                        }
                    }
                }
                "long" | "长休" => {
                    if die.is_some() {
                        bail!("--die is only for short rests");
                    }
                    let prev_mixed: Vec<(String, u32, i32, i32)> = if !m.dead && book.rs == "2014" {
                        mixed
                            .iter()
                            .map(|(k, d)| {
                                let r = &m.resources[k];
                                (k.clone(), *d, r.current, r.max)
                            })
                            .collect()
                    } else {
                        Vec::new()
                    };
                    m.long_rest_for_edition(&book.rs, &dying, prone.as_deref(), &mut log);
                    if !prev_mixed.is_empty() {
                        let total_max: i32 = prev_mixed.iter().map(|(_, _, _, max)| *max).sum();
                        let mut budget = (total_max / 2).max(1);
                        for (k, _d, prev_cur, max) in prev_mixed {
                            let missing = (max - prev_cur).max(0);
                            let regain = missing.min(budget);
                            budget -= regain;
                            if let Some(r) = m.resources.get_mut(&k) {
                                r.current = (prev_cur + regain).min(max);
                            }
                        }
                    }
                    if !m.dead && cf.exhaustion > 0 {
                        if book.rs == "2014" && !food_and_water {
                            log.push(format!(
                                "力竭保持 {} 级（2014 长休需要确认已进食和饮水）",
                                cf.exhaustion
                            ));
                        } else {
                            cf.exhaustion -= 1;
                            log.push(format!("exhaustion → {}", cf.exhaustion));
                        }
                    }
                    if consume_supplies {
                        if let Some(msg) = crate::supplies::consume_for_long_rest(save_dir, 1)? {
                            log.push(msg);
                        }
                    }
                }
                _ => bail!("rest short|long"),
            }
            sync_hp_conditions(m, &dying)?;
            format!(
                "{}休息：{}（HP {}/{}）",
                if kind.starts_with('s') || kind == "短休" {
                    "短"
                } else {
                    "长"
                },
                log.join("；"),
                m.hp,
                m.max_hp
            )
        }
        Op::Condition { action, name } => {
            let n = name.trim().to_lowercase();
            match action.as_str() {
                "add" | "+" => {
                    if !m.conditions.iter().any(|c| c.condition == n) {
                        m.conditions.push(condition(&n)?);
                    }
                    format!("获得状态 {n}")
                }
                "remove" | "rm" | "-" => {
                    let before = m.conditions.len();
                    m.conditions.retain(|c| c.condition != n);
                    if before == m.conditions.len() {
                        bail!("{} is not {n}", cf.name);
                    }
                    format!("解除状态 {n}")
                }
                _ => bail!("condition add|remove <name>"),
            }
        }
        Op::Exhaustion { value } => {
            let before = cf.exhaustion;
            let v = value.trim();
            cf.exhaustion = if let Some(d) = v.strip_prefix('+') {
                before + d.parse::<i32>()?
            } else if v.starts_with('-') {
                before + v.parse::<i32>()?
            } else {
                v.parse::<i32>()?
            }
            .clamp(0, 6);
            if cf.exhaustion >= 6 {
                m.dead = true;
            }
            format!("力竭 {before}→{}", cf.exhaustion)
        }
        Op::Inspiration { state } => {
            cf.inspiration = matches!(state.as_str(), "on" | "yes" | "1" | "true" | "gain" | "+");
            format!("激励 {}", if cf.inspiration { "获得" } else { "用掉" })
        }
        Op::DeathSave { result } => {
            if m.hp > 0 {
                bail!("{} is not at 0 HP", cf.name);
            }
            let ds = &mut m.death_saves;
            let text = match result.as_str() {
                "roll" => {
                    let d = rng.roll_die(20);
                    let line = match d {
                        20 => {
                            m.hp = 1;
                            m.death_saves = Default::default();
                            "死亡豁免 d20=20，恢复 1 HP".to_string()
                        }
                        1 => {
                            ds.failures = (ds.failures + 2).min(3);
                            "死亡豁免 d20=1，失败 ×2".to_string()
                        }
                        d if d >= 10 => {
                            ds.successes += 1;
                            format!("死亡豁免 d20={d}，成功")
                        }
                        d => {
                            ds.failures += 1;
                            format!("死亡豁免 d20={d}，失败")
                        }
                    };
                    rolls.push(("死亡豁免", line.clone()));
                    line
                }
                "success" => {
                    ds.successes += 1;
                    "死亡豁免成功".into()
                }
                "fail" => {
                    ds.failures += 1;
                    "死亡豁免失败".into()
                }
                "stable" => {
                    ds.stable = true;
                    "已稳定".into()
                }
                _ => bail!("death-save roll|success|fail|stable"),
            };
            let ds = &mut m.death_saves;
            if ds.successes >= 3 {
                ds.stable = true;
                ds.successes = 0;
                ds.failures = 0;
            }
            if ds.failures >= 3 {
                ds.dead = true;
                m.dead = true;
            }
            sync_hp_conditions(m, &dying)?;
            format!(
                "{text}（HP {}，{}成功/{}失败{}）",
                m.hp,
                m.death_saves.successes,
                m.death_saves.failures,
                if m.dead {
                    "，死亡"
                } else if m.death_saves.stable {
                    "，稳定"
                } else {
                    ""
                }
            )
        }
        Op::Gold {
            action,
            coins,
            reason,
        } => {
            let cp = crate::progress::to_cp(coins.pp, coins.gp, coins.ep, coins.sp, coins.cp);
            if cp <= 0 {
                bail!("give an amount, e.g. --gp 5");
            }
            let why = reason.unwrap_or_else(|| format!("{} 金钱", cf.name));
            let op = match action.as_str() {
                "add" | "+" => crate::progress::LootOp::Add {
                    to: &id,
                    cp,
                    items: &[],
                },
                "spend" | "-" => crate::progress::LootOp::Spend {
                    from: &id,
                    cp,
                    items: &[],
                },
                _ => bail!("gold add|spend --gp N"),
            };
            out.extend(
                crate::progress::loot(save_dir, op, Some(&why))?
                    .into_iter()
                    .take(1),
            );
            String::new()
        }
        Op::Item {
            action,
            name,
            qty,
            equip,
            bonus,
            ac_bonus,
            ammo,
            charges_max,
            recharge_dice,
            break_on_zero,
            canon,
            original,
        } => {
            let name = name.join(" ");
            if name.trim().is_empty() {
                bail!("item {action} <name>");
            }
            if action != "add" && (canon || original.is_some()) {
                bail!("--canon/--original 只用于 `item add`");
            }
            let res = match action.as_str() {
                "add" => {
                    let mut it = parse_item(&name);
                    if let Some(q) = qty {
                        it.qty = q;
                    }
                    if let Some(id) = &original {
                        crate::original::validate_item_reference(save_dir, id)?;
                        it.original = Some(id.trim().to_string());
                    } else if !canon && !crate::original::is_canon_item(&it.name, book) {
                        bail!(
                            "物品「{}」不在规则/剧本数据里。确认书里有这件东西就加 --canon；是原创物品就先 `talkdnd original add --type item --name \"{}\" --rarity <稀有度>`，再用 `--original O-xxx` 加入。",
                            it.name,
                            it.name
                        );
                    }
                    it.equipped = equip;
                    it.bonus = bonus.unwrap_or(0);
                    it.ac_bonus = ac_bonus.unwrap_or(0);
                    it.ammo |= ammo;
                    if let Some(max_c) = charges_max {
                        if max_c <= 0 {
                            bail!("--charges-max 必须为正整数");
                        }
                        if let Some(expr) = recharge_dice.as_deref() {
                            expr.parse::<combat_sim::dice::DiceExpr>()
                                .map_err(|e| anyhow!("invalid --recharge-dice `{expr}`: {e}"))?;
                        }
                        it.charges = Some(ItemCharges {
                            current: max_c,
                            max: max_c,
                            recharge_dice: recharge_dice.clone(),
                            break_on_zero,
                        });
                    } else if recharge_dice.is_some() || break_on_zero {
                        bail!("--recharge-dice / --break-on-zero 需要同时指定 --charges-max");
                    }
                    let label = format!("{} ×{}", it.name, it.qty);
                    match cf
                        .inventory
                        .iter()
                        .position(|x| x.name.eq_ignore_ascii_case(&it.name))
                    {
                        Some(i) => {
                            if let Some(new_id) = &it.original {
                                match &cf.inventory[i].original {
                                    Some(old_id) if old_id != new_id => bail!(
                                        "同名物品已标为原创 {old_id}，不能再作为 {new_id} 加入"
                                    ),
                                    None => cf.inventory[i].original = Some(new_id.clone()),
                                    _ => {}
                                }
                            }
                            cf.inventory[i].qty += it.qty;
                            if let Some(ch) = it.charges {
                                cf.inventory[i].charges = Some(ch);
                            }
                        }
                        None => cf.inventory.push(it),
                    }
                    format!(
                        "获得物品 {label}{}{}{}",
                        if equip { "（已装备）" } else { "" },
                        match &original {
                            Some(id) => format!("（原创 {id}）"),
                            None => String::new(),
                        },
                        match charges_max {
                            Some(m) => format!("（充能 {m}/{m}）"),
                            None => String::new(),
                        }
                    )
                }
                "remove" | "rm" | "drop" => {
                    let i = cf.find_item(&name)?;
                    let q = qty.unwrap_or(cf.inventory[i].qty);
                    let n = cf.inventory[i].name.clone();
                    if q >= cf.inventory[i].qty {
                        cf.inventory.remove(i);
                    } else {
                        cf.inventory[i].qty -= q;
                    }
                    format!("失去物品 {n} ×{q}")
                }
                "equip" | "unequip" => {
                    let i = cf.find_item(&name)?;
                    let on = action == "equip";
                    if on && armor_of(&cf.inventory[i].name).is_some() {
                        for it in cf.inventory.iter_mut() {
                            if armor_of(&it.name).is_some() {
                                it.equipped = false;
                            }
                        }
                    }
                    cf.inventory[i].equipped = on;
                    if let Some(b) = bonus {
                        cf.inventory[i].bonus = b;
                    }
                    if let Some(b) = ac_bonus {
                        cf.inventory[i].ac_bonus = b;
                    }
                    format!(
                        "{}{}",
                        if on { "装备 " } else { "卸下 " },
                        cf.inventory[i].name
                    )
                }
                "attune" | "unattune" => {
                    let i = cf.find_item(&name)?;
                    let on = action == "attune";
                    if on
                        && !cf.inventory[i].attuned
                        && cf.inventory.iter().filter(|x| x.attuned).count() >= 3
                    {
                        bail!("already attuned to 3 items");
                    }
                    cf.inventory[i].attuned = on;
                    format!(
                        "{}同调 {}",
                        if on { "" } else { "解除" },
                        cf.inventory[i].name
                    )
                }
                "charge" | "spend" => {
                    let i = cf.find_item(&name)?;
                    let spend = qty.unwrap_or(1);
                    if spend <= 0 {
                        bail!("--qty 必须为正整数");
                    }
                    if cf.inventory[i].broken {
                        bail!("{} 已损坏，无法消耗充能", cf.inventory[i].name);
                    }
                    let item_name = cf.inventory[i].name.clone();
                    let ch = cf.inventory[i]
                        .charges
                        .as_mut()
                        .ok_or_else(|| anyhow!("{item_name} 没有充能记录"))?;
                    if ch.current < spend {
                        bail!("{item_name} 充能不足：仅剩 {}/{}", ch.current, ch.max);
                    }
                    ch.current -= spend;
                    let left = ch.current;
                    let max = ch.max;
                    let should_check_break = left == 0 && ch.break_on_zero;
                    let mut extra = String::new();
                    if should_check_break {
                        let d = rng.roll_die(20);
                        let entry = format!("{item_name} 归零损坏检定：d20={d}");
                        rolls.push(("充能物品损坏检定", entry));
                        if d == 1 {
                            cf.inventory[i].broken = true;
                            extra = "；归零检定 d20=1，物品损坏！".into();
                        } else {
                            extra = format!("；归零检定 d20={d}，完好");
                        }
                    }
                    format!("消耗 {item_name} 充能 ×{spend}（剩 {left}/{max}）{extra}")
                }
                "recharge" => {
                    let i = cf.find_item(&name)?;
                    if cf.inventory[i].broken {
                        bail!("{} 已损坏，无法充能", cf.inventory[i].name);
                    }
                    let item_name = cf.inventory[i].name.clone();
                    let ch = cf.inventory[i]
                        .charges
                        .as_mut()
                        .ok_or_else(|| anyhow!("{item_name} 没有充能记录"))?;
                    let before = ch.current;
                    let (gain, detail) = if let Some(q) = qty {
                        if q <= 0 {
                            bail!("--qty 必须为正整数");
                        }
                        (q, format!("+{q}"))
                    } else if let Some(expr_str) =
                        recharge_dice.as_deref().or(ch.recharge_dice.as_deref())
                    {
                        let expr = expr_str
                            .parse::<combat_sim::dice::DiceExpr>()
                            .map_err(|e| anyhow!("invalid recharge dice `{expr_str}`: {e}"))?;
                        let r = expr.roll(rng);
                        let entry = format!("{item_name} 充能 {expr_str}: {}", r.total);
                        rolls.push(("充能物品恢复", entry));
                        (r.total.max(0), format!("{expr_str} → +{}", r.total.max(0)))
                    } else {
                        (ch.max - ch.current, "满充能".into())
                    };
                    ch.current = (ch.current + gain).min(ch.max);
                    format!(
                        "恢复 {item_name} 充能（{detail}，{before}→{}/{}）",
                        ch.current, ch.max
                    )
                }
                _ => bail!("item add|remove|equip|unequip|attune|unattune|charge|recharge <name>"),
            };
            recompute(cf, book);
            res
        }
        Op::Ammo { name, delta } => {
            let i = cf.find_item(&name)?;
            let it = &mut cf.inventory[i];
            if it.qty + delta < 0 {
                bail!("{} has only {} {}", cf.name, it.qty, it.name);
            }
            it.qty += delta;
            format!("弹药 {} {delta:+}（剩 {}）", it.name, it.qty)
        }
        Op::Note { text } => {
            let t = text.join(" ");
            cf.notes.push(t.clone());
            format!("笔记：{t}")
        }
        Op::DmNote { text } => {
            let t = text.join(" ");
            if !cf.dm_notes.is_empty() {
                cf.dm_notes.push('\n');
            }
            cf.dm_notes += &format!("- {t}");
            String::new()
        }
        Op::Set {
            field,
            value,
            class,
            option,
            no_gold,
            no_items,
        } => {
            let v = value.join(" ").trim().to_string();
            match field.as_str() {
                "fighting-style" | "style" => {
                    let sid = crate::chargen::slug(&v);
                    match options::style(&sid) {
                        None => out.push(format!("warning: `{sid}` is not a known fighting style; recorded, the DM rules its effect")),
                        Some(st) if !st.rulesets.contains(&cf.ruleset) => out.push(format!("warning: {} is not a {} option", st.name, cf.ruleset)),
                        _ => {}
                    }
                    if let Some(c) = cf.class() {
                        match options::style_for_class(&cf.ruleset, &c) {
                            None => out.push(format!("warning: {c} has no Fighting Style feature")),
                            Some((l, allowed)) => {
                                if cf.level() < l {
                                    out.push(format!(
                                        "warning: {c} gets a Fighting Style at level {l}"
                                    ));
                                }
                                if !allowed.contains(&sid) {
                                    out.push(format!(
                                        "warning: `{sid}` is not on the {c} list ({})",
                                        allowed.join(", ")
                                    ));
                                }
                            }
                        }
                    }
                    cf.fighting_style = Some(sid.clone());
                    if cf.ruleset == "2024" {
                        let feat = options::style(&sid)
                            .map(|s| s.name.clone())
                            .unwrap_or(sid.clone());
                        let feat = format!("Fighting Style: {feat}");
                        cf.feats.retain(|f| !f.starts_with("Fighting Style:"));
                        cf.feats.push(feat);
                    }
                    recompute(cf, book);
                    format!("战斗风格 {sid}（攻击/AC 已按规则重算）")
                }
                "background" => {
                    let msgs = apply_background(
                        save_dir,
                        cf,
                        book,
                        &v,
                        option.as_deref(),
                        no_gold,
                        no_items,
                    )?;
                    out.extend(msgs.iter().skip(1).cloned());
                    msgs.join("；")
                }
                "feats" => {
                    cf.feats = list(&v);
                    format!("专长 {}", cf.feats.join("、"))
                }
                "languages" => {
                    cf.languages = list(&v);
                    format!("语言 {}", cf.languages.join("、"))
                }
                "tools" => {
                    cf.tools = list(&v);
                    format!("工具 {}", cf.tools.join("、"))
                }
                "features" => {
                    cf.features.extend(list(&v));
                    format!("特性 {v}")
                }
                "masteries" => {
                    cf.masteries = list(&v).iter().map(|x| crate::chargen::slug(x)).collect();
                    recompute(cf, book);
                    format!("武器精通 {}", cf.masteries.join("、"))
                }
                "weapon-prof" => {
                    cf.weapon_prof = list(&v);
                    recompute(cf, book);
                    format!("武器熟练 {v}")
                }
                "ac-base" => {
                    cf.ac_base = v.parse().context("ac-base N")?;
                    recompute(cf, book);
                    format!("基础 AC {}", cf.ac_base)
                }
                "class" => {
                    let c = crate::chargen::slug(&v);
                    cf.info.insert("class".into(), c.clone());
                    format!("职业 {c}")
                }
                "subclass" => {
                    let sid = crate::chargen::slug(&v);
                    if sid.is_empty() {
                        bail!("subclass id is empty");
                    }
                    let root = save_dir.parent().and_then(|p| p.parent());
                    let use_spell_points =
                        crate::settings::get(save_dir).optional_rules.spell_points;
                    if cf.is_multiclass() {
                        let class_id = class
                            .as_deref()
                            .map(crate::chargen::slug)
                            .filter(|s| !s.is_empty())
                            .ok_or_else(|| {
                                anyhow!(
                                    "兼职角色设置子职时必须指定 --class <id>（当前职业：{}）",
                                    cf.class_summary()
                                )
                            })?;
                        let idx = cf
                            .classes
                            .iter()
                            .position(|c| c.id.eq_ignore_ascii_case(&class_id))
                            .ok_or_else(|| {
                                anyhow!(
                                    "{} 没有职业 `{class_id}`（当前职业：{}）",
                                    cf.name,
                                    cf.class_summary()
                                )
                            })?;
                        let class_level = cf.classes[idx].level;
                        if let Some(cd) = book.class(&class_id) {
                            let unlock = cd.subclass_level.unwrap_or(3);
                            if class_level < unlock {
                                out.push(format!(
                                    "warning: {class_id} chooses a subclass at level {unlock} (current {class_id} level {class_level})"
                                ));
                            }
                            if let Some(sub) = cd.subclasses.get(&sid) {
                                for (lv, fname, summary) in &sub.features {
                                    if *lv <= class_level {
                                        let line = if summary.trim().is_empty() {
                                            format!("子职特性：{fname}")
                                        } else {
                                            format!("子职特性：{fname}（{summary}）")
                                        };
                                        if !cf.features.contains(&line) {
                                            cf.features.push(line);
                                        }
                                    }
                                }
                                if !sub.spells.is_empty() || !cf.spells_by_class.is_empty() {
                                    out.push(format!(
                                        "hint: run `talkdnd char {} spells sync` to refresh subclass/spell refs",
                                        cf.id
                                    ));
                                }
                            } else {
                                let known: Vec<&str> =
                                    cd.subclasses.keys().map(String::as_str).collect();
                                let list = if known.is_empty() {
                                    "none".to_string()
                                } else {
                                    known.join(", ")
                                };
                                out.push(format!(
                                    "warning: `{sid}` is not in {class_id}'s loaded subclass data (known: {list}); recorded, apply non-SRD effects by hand or via `dm-note`"
                                ));
                            }
                        }
                        cf.classes[idx].subclass = Some(sid.clone());
                        if cf.classes[idx].primary {
                            cf.info.insert("subclass".into(), sid.clone());
                        }
                        crate::progress::rebuild_classes_derived(
                            &mut cf.combat,
                            book,
                            root,
                            &cf.ruleset,
                            &cf.classes,
                            use_spell_points,
                        );
                        recompute(cf, book);
                        out.extend(crate::classdata::sync_combat_feature_refs(
                            &mut cf.combat,
                            book,
                            &cf.ruleset,
                            &cf.classes,
                        )?);
                        format!("{class_id} 子职 {sid}（特性与职业派生资源已更新）")
                    } else {
                        let class_id = cf
                            .class()
                            .ok_or_else(|| anyhow!("set class first (`char set class <id>`)"))?;
                        if let Some(explicit) = class.as_deref() {
                            let exp = crate::chargen::slug(explicit);
                            if !exp.is_empty() && !exp.eq_ignore_ascii_case(&class_id) {
                                bail!("{} 的职业是 `{class_id}`，不是 `{exp}`", cf.name);
                            }
                        }
                        if let Some(cd) = book.class(&class_id) {
                            let unlock = cd.subclass_level.unwrap_or(3);
                            if cf.level() < unlock {
                                out.push(format!(
                                    "warning: {class_id} chooses a subclass at level {unlock} (current level {})",
                                    cf.level()
                                ));
                            }
                            if let Some(sub) = cd.subclasses.get(&sid) {
                                for (lv, fname, summary) in &sub.features {
                                    if *lv <= cf.level() {
                                        let line = if summary.trim().is_empty() {
                                            format!("子职特性：{fname}")
                                        } else {
                                            format!("子职特性：{fname}（{summary}）")
                                        };
                                        if !cf.features.contains(&line) {
                                            cf.features.push(line);
                                        }
                                    }
                                }
                                if !sub.spells.is_empty() || cf.spells.is_some() {
                                    out.push(format!(
                                        "hint: run `talkdnd char {} spells sync` to refresh subclass/spell refs",
                                        cf.id
                                    ));
                                }
                            } else {
                                let known: Vec<&str> =
                                    cd.subclasses.keys().map(String::as_str).collect();
                                let list = if known.is_empty() {
                                    "none".to_string()
                                } else {
                                    known.join(", ")
                                };
                                out.push(format!(
                                    "warning: `{sid}` is not in {class_id}'s loaded subclass data (known: {list}); recorded, apply non-SRD effects by hand or via `dm-note`"
                                ));
                            }
                        }
                        cf.info.insert("subclass".into(), sid.clone());
                        let level = cf.level();
                        crate::progress::rebuild_class_derived(
                            &mut cf.combat,
                            book,
                            root,
                            &cf.ruleset,
                            &class_id,
                            Some(&sid),
                            level,
                            use_spell_points,
                        );
                        recompute(cf, book);
                        let sync_classes = vec![ClassEntry {
                            id: class_id.clone(),
                            level,
                            subclass: Some(sid.clone()),
                            primary: true,
                        }];
                        out.extend(crate::classdata::sync_combat_feature_refs(
                            &mut cf.combat,
                            book,
                            &cf.ruleset,
                            &sync_classes,
                        )?);
                        format!("子职 {sid}（特性与职业派生资源已更新）")
                    }
                }
                k @ ("alignment" | "traits" | "personality" | "ideals" | "bonds" | "flaws"
                | "appearance" | "backstory" | "allies" | "player" | "species") => {
                    let k = if k == "personality" { "traits" } else { k };
                    cf.info.insert(k.into(), v.clone());
                    format!("{k}：{v}")
                }
                other => bail!("unknown field `{other}`"),
            }
        }
        Op::Spells {
            json: _,
            class,
            cmd: Some(SpellsCmd::Adopt { maps }),
        } => spells_adopt(cf, book, &maps, class.as_deref())?,
        Op::Spells {
            json: _,
            class,
            cmd: Some(SpellsCmd::Sync { dry_run }),
        } => spells_sync(cf, book, save_dir, dry_run, class.as_deref(), out)?,
        Op::Spells {
            json: _,
            class,
            cmd: Some(SpellsCmd::Terrain { terrain }),
        } => spells_terrain(cf, book, &terrain, class.as_deref())?,
        Op::Features {
            cmd: FeaturesCmd::Sync,
        } => features_sync(cf, book, out)?,
        Op::Spells { json, class, cmd } => {
            let json = json || matches!(cmd, Some(SpellsCmd::Show { json: true }));
            let lines = spells_view_for(cf, ps, book, json, class.as_deref())?;
            out.extend(lines);
            String::new()
        }
        Op::Prepare { spell, class } => spells_prepare(cf, book, &spell, class.as_deref(), out)?,
        Op::Unprepare { spell, class } => spells_unprepare(cf, book, &spell, class.as_deref())?,
        Op::Learn { spell, class } => spells_learn(cf, book, &spell, class.as_deref())?,
        Op::Scribe {
            spell,
            class,
            hours,
            cost_gp,
        } => spells_scribe(
            cf,
            book,
            save_dir,
            &spell,
            class.as_deref(),
            hours,
            cost_gp,
            out,
        )?,
        Op::Ritual { spell, class } => spells_ritual(cf, book, save_dir, &spell, class.as_deref())?,
        Op::Batch { .. } => bail!("batch cannot nest"),
    };
    Ok(msg)
}

/// Collect mixed Hit Dice resource pools (`hit-dice-d10`, `hit-dice-d6`, ...),
/// sorted from largest die size to smallest.
fn mixed_hit_dice_pools(m: &Member) -> Vec<(String, u32)> {
    let mut pools: Vec<(String, u32)> = m
        .resources
        .keys()
        .filter_map(|k| {
            let sides: u32 = k.strip_prefix("hit-dice-d")?.parse().ok()?;
            (sides >= 2).then(|| (k.clone(), sides))
        })
        .collect();
    pools.sort_by_key(|a| std::cmp::Reverse(a.1));
    pools
}

fn parse_die_spec(spec: &str) -> Result<u32> {
    let s = spec.trim().to_lowercase();
    let num = s.strip_prefix('d').unwrap_or(&s);
    let sides: u32 = num
        .parse()
        .map_err(|_| anyhow!("invalid --die `{spec}`; expected e.g. `d10` or `d6`"))?;
    if sides < 2 {
        bail!("invalid --die `{spec}`; die size must be >= 2");
    }
    Ok(sides)
}

fn m_keys(combat: &Value) -> String {
    match combat.get("resources") {
        Some(Value::Mapping(m)) => m
            .keys()
            .filter_map(|k| k.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        _ => "-".into(),
    }
}

/// `char <who> features sync`: add the class-granted combat refs that a sheet
/// made before v1.15 may be missing. Add-only and idempotent; hand-written
/// refs and params are kept.
fn features_sync(cf: &mut CharFile, book: &Book, out: &mut Vec<String>) -> Result<String> {
    let classes = cf.effective_classes();
    let mut lines =
        crate::classdata::sync_combat_feature_refs(&mut cf.combat, book, &cf.ruleset, &classes)?;
    let prof = (cf.level().clamp(1, 20) - 1) / 4 + 2;
    lines.extend(crate::classdata::sync_feat_combat_refs(
        &mut cf.combat,
        &cf.ruleset,
        &cf.feats,
        prof,
    )?);
    let count = lines.len();
    if count == 0 {
        out.push("combat block: class features already in sync".into());
        Ok(String::new())
    } else {
        out.extend(lines);
        Ok(format!(
            "combat block: class features synced ({count} change(s))"
        ))
    }
}

/// `talkdnd char <who> <op>`: load, apply (all ops of a batch), log once per
/// op, then write yaml + party state + rendered sheet. Atomic: nothing is
/// written when any op fails.
pub fn run(save_dir: &Path, who: &str, op: Op, rng: &mut dyn DiceRng) -> Result<Vec<String>> {
    run_with_seed(save_dir, who, op, rng, false)
}

pub fn run_with_seed(
    save_dir: &Path,
    who: &str,
    op: Op,
    rng: &mut dyn DiceRng,
    seeded: bool,
) -> Result<Vec<String>> {
    let rs = save::edition(save_dir)?;
    let root = save_dir.parent().and_then(|p| p.parent());
    let book = Book::load(&rs, root)?;
    if who == "all" || who == "party" {
        let Op::Rest {
            kind,
            hd,
            die,
            food_and_water,
            consume_supplies,
        } = op
        else {
            bail!("`all` works with `rest` only");
        };
        if consume_supplies && (kind == "short" || kind == "短休") {
            bail!("--consume-supplies is only for long rests");
        }
        let per_member_op = Op::Rest {
            kind: kind.clone(),
            hd,
            die: die.clone(),
            food_and_water,
            consume_supplies: false,
        };
        let mut out = Vec::new();
        let mut rested_count = 0u32;
        for id in crate::start::party_ids(save_dir) {
            if check::find(&check::sheets(save_dir), &id).is_ok() {
                out.extend(run_with_seed(
                    save_dir,
                    &id,
                    per_member_op.clone(),
                    rng,
                    seeded,
                )?);
                rested_count += 1;
            }
        }
        if consume_supplies && (kind == "long" || kind == "长休") && rested_count > 0 {
            if let Some(msg) = crate::supplies::consume_for_long_rest(save_dir, rested_count)? {
                out.push(msg);
            }
        }
        return Ok(out);
    }
    let (mut cf, migrated) = load(save_dir, who, &book)?;
    let mut ps = party(save_dir, &cf)?;
    let ops = match op {
        Op::Batch { ops } => parse_batch(&ops.join(" "))?,
        o => vec![o],
    };
    // `spells` / `spells --json` is a read-only view (§4.3): it never
    // writes the sheet, the party state or the rendered Markdown.
    if let [Op::Spells { json, class, cmd }] = &ops[..] {
        if !matches!(
            cmd,
            Some(SpellsCmd::Adopt { .. } | SpellsCmd::Sync { .. } | SpellsCmd::Terrain { .. })
        ) {
            let json = *json || matches!(cmd, Some(SpellsCmd::Show { json: true }));
            return spells_view_for(&cf, &ps, &book, json, class.as_deref());
        }
    }
    let mut out = Vec::new();
    if migrated {
        out.push(format!(
            "migrated {} → sheets/{}.yaml (the Markdown sheet is now rendered from it)",
            cf.file, cf.id
        ));
    }
    let mut msgs = Vec::new();
    let mut roll_entries = Vec::new();
    for o in ops {
        let msg = apply_with_rolls(
            save_dir,
            &mut cf,
            &mut ps,
            &book,
            o,
            rng,
            &mut out,
            &mut roll_entries,
        )?;
        if !msg.is_empty() {
            msgs.push(msg);
        }
    }
    commit(save_dir, &cf, &ps)?;
    for (what, text) in roll_entries {
        crate::rolls::append(save_dir, &cf.name, what, &text, seeded)?;
    }
    if migrated {
        log_line(
            save_dir,
            &cf.name,
            "角色卡迁移为结构化数据（sheets/，内容不变）",
        )?;
    }
    if !msgs.is_empty() {
        log_line(save_dir, &cf.name, &msgs.join("；"))?;
        out.push(msgs.join("；"));
    }
    out.push(status_line(&cf, ps.members.get(&cf.id)));
    Ok(out)
}
