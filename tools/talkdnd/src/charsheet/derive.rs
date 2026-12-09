use super::*;
/// Recompute AC and weapon attacks from equipped items and the fighting style.
pub fn recompute(cf: &mut CharFile, book: &Book) {
    let rs = cf.ruleset.clone();
    let style = cf.fighting_style.clone().unwrap_or_default();
    let dex = cf.m("dex");
    // AC.
    let armor = cf
        .inventory
        .iter()
        .filter(|i| i.equipped)
        .find_map(|i| armor_of(&i.name));
    let shield = cf
        .inventory
        .iter()
        .any(|i| i.equipped && is_shield(&i.name));
    let mut ac = match armor {
        Some((_, base, cap)) => base + cap.map_or(dex, |c| dex.min(c)),
        None => cf.ac_base,
    };
    if shield {
        ac += 2;
    }
    ac += cf
        .inventory
        .iter()
        .filter(|i| i.equipped)
        .map(|i| i.ac_bonus)
        .sum::<i32>();
    if style == "defense" && (armor.is_some() || (cf.ac_base_armored && !cf.ac_base_has_style)) {
        ac += 1;
    }
    cf.set("ac", Value::Number(ac.into()));

    // Weapon attacks.
    let prof = cf.prof();
    let class_def = classdata::ClassDef {
        weapons: cf.weapon_prof.clone(),
        ..Default::default()
    };
    let old: Vec<Value> = match cf.combat.get("attacks") {
        Some(Value::Sequence(v)) => v.clone(),
        _ => Vec::new(),
    };
    let is_weapon_id = |id: &str| {
        let base = id.strip_suffix("-2h").unwrap_or(id);
        book.weapons.iter().any(|w| w.id == base)
    };
    let old_by_id: BTreeMap<String, Value> = old
        .iter()
        .filter_map(|a| Some((a.get("id")?.as_str()?.to_string(), a.clone())))
        .collect();
    let mut out: Vec<Value> = Vec::new();
    let mut seen = Vec::new();
    for it in cf.inventory.iter().filter(|i| i.equipped) {
        let Some(wid) = classdata::weapons_in(std::slice::from_ref(&it.name), book)
            .into_iter()
            .next()
        else {
            continue;
        };
        if seen.contains(&wid) {
            continue;
        }
        seen.push(wid.clone());
        let Some(w) = book.weapons.iter().find(|w| w.id == wid) else {
            continue;
        };
        let w = w.for_ruleset(&rs);
        let ability = if w.ranged || (w.has("finesse") && cf.m("dex") > cf.m("str")) {
            "dex"
        } else {
            "str"
        };
        let am = cf.m(ability);
        let is_prof = classdata::proficient(Some(&class_def), &w);
        let mut to_hit = am + if is_prof { prof } else { 0 } + it.bonus;
        // Keep a larger die from the old attack (e.g. monk martial arts).
        let mut die = w.dice.clone();
        if let Some(prev) = old_by_id
            .get(&wid)
            .and_then(|a| a.get("damage"))
            .and_then(|d| d.get(0))
            .and_then(|d| d.get("dice"))
            .and_then(|d| d.as_str())
        {
            let pd: String = prev
                .chars()
                .take_while(|c| *c != '+' && *c != '-')
                .collect();
            let size = |d: &str| {
                d.split_once('d')
                    .and_then(|(_, s)| s.parse::<i32>().ok())
                    .unwrap_or(0)
            };
            if pd.starts_with("1d") && die.starts_with("1d") && size(&pd) > size(&die) {
                die = pd;
            }
        }
        let kind = if w.ranged {
            "ranged"
        } else if w.has("thrown") {
            "melee_or_ranged"
        } else {
            "melee"
        };
        if style == "archery" && kind == "ranged" {
            to_hit += 2;
        }
        let two_handed = w.has("two-handed");
        let mut dmg_bonus = am + it.bonus;
        if style == "dueling" && kind != "ranged" && !two_handed {
            dmg_bonus += 2;
        }
        let mk = |id: String, name: String, dice: String, gwf: bool| -> Value {
            let mut m = Mapping::new();
            let s = |x: &str| Value::String(x.to_string());
            m.insert(s("id"), s(&id));
            m.insert(s("name"), s(&name));
            m.insert(s("kind"), s(kind));
            m.insert(s("ability"), s(ability));
            m.insert(s("to_hit"), Value::Number(to_hit.into()));
            let mut d = Mapping::new();
            d.insert(s("dice"), s(&dice));
            d.insert(s("type"), s(&w.dtype));
            m.insert(s("damage"), Value::Sequence(vec![Value::Mapping(d)]));
            if !w.ranged {
                m.insert(
                    s("reach"),
                    Value::Number((if w.has("reach") { 10 } else { 5 }).into()),
                );
            }
            if let Some([a, b]) = w.range {
                m.insert(
                    s("range"),
                    Value::Sequence(vec![Value::Number(a.into()), Value::Number(b.into())]),
                );
            }
            if !w.properties.is_empty() {
                m.insert(
                    s("properties"),
                    Value::Sequence(w.properties.iter().map(|p| s(p)).collect()),
                );
            }
            if let Some(ms) = w.mastery.as_ref().filter(|_| cf.masteries.contains(&w.id)) {
                m.insert(s("mastery"), s(ms));
            }
            if gwf {
                if rs == "2024" {
                    m.insert(s("damage_die_min"), Value::Number(3.into()));
                } else {
                    m.insert(s("reroll_damage_below"), Value::Number(2.into()));
                }
            }
            Value::Mapping(m)
        };
        let gwf = style == "great-weapon-fighting" && kind != "ranged";
        out.push(mk(
            w.id.clone(),
            w.name.clone(),
            classdata::dmg(&die, dmg_bonus),
            gwf && two_handed,
        ));
        if let Some(v) = &w.v {
            if kind != "ranged" {
                let b2 = am + it.bonus; // Dueling does not apply two-handed.
                out.push(mk(
                    format!("{}-2h", w.id),
                    format!("{} (two-handed)", w.name),
                    classdata::dmg(v, b2),
                    gwf,
                ));
            }
        }
    }
    let kept: Vec<Value> = old
        .into_iter()
        .filter(|a| {
            let id = a.get("id").and_then(|v| v.as_str()).unwrap_or("");
            !is_weapon_id(id)
        })
        .collect();
    out.extend(kept);
    cf.set("attacks", Value::Sequence(out));
}

/// After `chargen sheet`: build the structured file from the creation choices
/// and render the sheet from it (replaces any earlier draft for this id).
pub fn from_chargen(
    save_dir: &Path,
    c: &crate::chargen::Creation,
    book: &Book,
    sheet_file: &Path,
) -> Result<CharFile> {
    let sheets = check::sheets(save_dir);
    let s = sheets
        .iter()
        .find(|s| s.file == sheet_file)
        .context("written sheet not found")?;
    let fresh = migrate(save_dir, s, book)?;
    let existing = if path(save_dir, &s.id).is_file() {
        let p = path(save_dir, &s.id);
        Some(parse_char_file(&p, &fs::read_to_string(&p)?)?)
    } else {
        None
    };
    let is_new = existing.is_none();
    let mut cf = existing.unwrap_or_else(|| fresh.clone());
    // The freshly written Markdown is the new build snapshot. Keep the old
    // tail (level-up records) unless the new sheet carries one.
    cf.file = fresh.file.clone();
    if cf.controller.is_none() {
        cf.controller = fresh.controller.clone();
    }
    cf.ruleset = fresh.ruleset.clone();
    cf.body_md = fresh.body_md.clone();
    cf.combat = fresh.combat.clone();
    if !fresh.tail_md.trim().is_empty() {
        cf.tail_md = fresh.tail_md.clone();
    }
    // The inventory table replaces chargen's duplicated gear section.
    if let Some(i) = cf.body_md.find("\n## 装备\n") {
        let rest = &cf.body_md[i + 1..];
        let end = rest[3..]
            .find("\n## ")
            .map(|j| i + 1 + 3 + j)
            .unwrap_or(cf.body_md.len());
        cf.body_md = format!("{}{}", &cf.body_md[..i], &cf.body_md[end..]);
    }
    // Build choices always follow the creation state.
    let put = |cf: &mut CharFile, k: &str, v: &Option<String>| {
        if let Some(v) = v {
            cf.info.insert(k.into(), v.clone());
        }
    };
    put(&mut cf, "class", &c.class);
    put(&mut cf, "subclass", &c.subclass);
    put(&mut cf, "species", &c.species);
    put(&mut cf, "background", &c.background);
    put(&mut cf, "alignment", &c.alignment);
    put(&mut cf, "traits", &c.personality);
    put(&mut cf, "ideals", &c.ideals);
    put(&mut cf, "bonds", &c.bonds);
    put(&mut cf, "flaws", &c.flaws);
    // Play choices are kept; only fill what the structured file does not have.
    if cf.fighting_style.is_none() {
        cf.fighting_style = c.fighting_style.clone();
    }
    if cf.feats.is_empty() {
        cf.feats = c.feats.clone();
    }
    if cf.languages.is_empty() {
        cf.languages = c.languages.clone();
    }
    if cf.tools.is_empty() {
        cf.tools = c.tools.clone();
    }
    if cf.masteries.is_empty() {
        cf.masteries = c.masteries.clone();
    }
    if cf.weapon_prof.is_empty() {
        if let Some(cd) = c.class.as_deref().and_then(|x| book.class(x)) {
            if !cd.weapons.is_empty() {
                cf.weapon_prof = cd.weapons.clone();
            }
        }
    }
    if let Some(bg) = c.background_def(Some(book)) {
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
    }
    if c.rs() == "2024" {
        if let Some(st) = c.fighting_style.as_deref().and_then(options::style) {
            let f = format!("Fighting Style: {}", st.name);
            if !cf.feats.contains(&f) {
                cf.feats.push(f);
            }
        }
    }
    // Starting equipment: add missing items, never remove what play added.
    if is_new {
        cf.inventory.clear();
    }
    let mut items = c.all_items(Some(book));
    if let Some(a) = c.armor.as_deref().filter(|a| *a != "none") {
        if !items.iter().any(|i| armor_of(i).map(|x| x.0) == Some(a)) {
            items.push(a.replace('-', " "));
        }
    }
    if c.shield && !items.iter().any(|i| is_shield(i)) {
        items.push("shield".into());
    }
    let mut armor_on = cf
        .inventory
        .iter()
        .any(|i| i.equipped && armor_of(&i.name).is_some());
    for raw in items {
        if options::is_placeholder(&raw) {
            continue;
        }
        let mut it = parse_item(&raw);
        let weapon = !classdata::weapons_in(std::slice::from_ref(&it.name), book).is_empty();
        let armor = armor_of(&it.name).is_some();
        let equipped = weapon || is_shield(&it.name) || (armor && !armor_on);
        armor_on |= armor;
        it.equipped = equipped;
        match cf
            .inventory
            .iter()
            .position(|x| x.name.eq_ignore_ascii_case(&it.name))
        {
            Some(i) => {
                if cf.inventory[i].qty < it.qty {
                    cf.inventory[i].qty = it.qty;
                }
                if is_new {
                    cf.inventory[i].equipped = equipped;
                }
            }
            None => cf.inventory.push(it),
        }
    }
    // Structured spell lists follow the creation state (schema 10 block);
    // re-running the sheet without structured lists keeps the existing block.
    if let Some(lists) = &c.spell_lists {
        cf.spells = Some(lists.clone());
    }
    if is_new {
        cf.ac_base = c.ac_unarmored();
        cf.ac_base_armored = false;
        cf.ac_base_has_style = false;
    }
    recompute(&mut cf, book);
    let ps = party(save_dir, &cf)?;
    commit(save_dir, &cf, &ps)?;
    Ok(cf)
}

// ---------- v1.6 T3: spell list commands (docs/SPELLCASTING.md §3.3/§3.4/§3.9/§4/§5.3) ----------

/// Class context for the spell commands: the class data, the spell universe
/// (§3.9) and the class-derived generation (slots, pact magic, arcanum) at
/// the sheet's level.
pub(super) struct SpellClass<'a> {
    pub(super) class: String,
    pub(super) cd: &'a classdata::ClassDef,
    pub(super) universe: BTreeMap<String, u8>,
    pub(super) gen: classdata::Generated,
    pub(super) level: i32,
    pub(super) subclass: Option<String>,
    /// Distinct terrains of the selected subclass's grants (empty without
    /// terrain-grouped grants).
    pub(super) terrains: Vec<String>,
    /// The character's chosen terrain (`lists.terrain`).
    pub(super) terrain: Option<String>,
}

impl<'a> SpellClass<'a> {
    /// Resolve a specific casting class on single-class or multiclass sheets.
    /// Fails closed for unknown classes, non-casting classes, ambiguous
    /// multiclass casters without `--class`, and source-data gaps (§3.3/§3.9).
    pub(super) fn open_for(cf: &CharFile, book: &'a Book, class_arg: Option<&str>) -> Result<Self> {
        let (class, class_level, subclass, lists_opt) = if cf.is_multiclass() {
            let casting: Vec<&ClassEntry> = cf
                .classes
                .iter()
                .filter(|c| book.class(&c.id).and_then(classdata::spell_mode).is_some())
                .collect();
            let entry = match class_arg {
                Some(wanted) => {
                    let w = wanted.trim().to_lowercase();
                    cf.classes
                        .iter()
                        .find(|c| c.id.eq_ignore_ascii_case(&w))
                        .ok_or_else(|| {
                            anyhow!(
                                "{} 没有职业 `{w}`（当前职业：{}）",
                                cf.name,
                                cf.class_summary()
                            )
                        })?
                }
                None => match casting.as_slice() {
                    [] => bail!("{} 没有施法职业：没有法术列表命令", cf.name),
                    [only] => *only,
                    many => {
                        let names: Vec<&str> = many.iter().map(|c| c.id.as_str()).collect();
                        bail!(
                            "{} 是多施法职业兼职（{}），请用 --class <职业> 指定操作哪个职业的法术列表",
                            cf.name,
                            names.join(" / ")
                        );
                    }
                },
            };
            let lists = cf.spells_by_class.get(&entry.id);
            (entry.id.clone(), entry.level, entry.subclass.clone(), lists)
        } else {
            let class = cf.class().ok_or_else(|| {
                anyhow!(
                    "{} 没有职业（先 `talkdnd char {} set class <职业>`）",
                    cf.name,
                    cf.id
                )
            })?;
            if let Some(wanted) = class_arg {
                let w = wanted.trim().to_lowercase();
                if !class.eq_ignore_ascii_case(&w) {
                    bail!("{} 的职业是 `{class}`，不是 `{w}`", cf.name);
                }
            }
            let cd = book.class(&class).ok_or_else(|| {
                anyhow!(
                    "职业 `{class}` 在 {} 数据里没有定义：本地数据缺失时先 `talkdnd data import`",
                    cf.ruleset
                )
            })?;
            let sub = subclass_of_cf(cf, cd);
            (class, cf.level(), sub, cf.spells.as_ref())
        };
        let cd = book.class(&class).ok_or_else(|| {
            anyhow!(
                "职业 `{class}` 在 {} 数据里没有定义：本地数据缺失时先 `talkdnd data import`",
                cf.ruleset
            )
        })?;
        if classdata::spell_mode(cd).is_none() {
            bail!("职业 `{class}` 不是施法职业：没有法术列表命令");
        }
        // The block's ability is an audit copy (§3.5): fail closed on drift.
        if let Some(lists) = lists_opt {
            if !lists.ability.is_empty() {
                let eff = effective_ability(cd, &class);
                if lists.ability != eff {
                    bail!(
                        "spells 块 ability `{}` 与职业数据 `{eff}` 不一致：fail closed（先修复角色卡或重新迁移）",
                        lists.ability
                    );
                }
            }
        }
        let terrain = lists_opt.and_then(|l| l.terrain.clone());
        // Subclass-aware universe (§3.9): evaluated at THIS class's own level.
        let universe = classdata::spell_universe(
            book,
            cd,
            subclass.as_deref(),
            class_level,
            terrain.as_deref(),
        );
        let terrains = classdata::subclass_terrains(cd, subclass.as_deref());
        let mut scores = BTreeMap::new();
        if let Some(abilities) = cf.combat.get("abilities") {
            for a in data::ABILITIES {
                scores.insert(
                    a.to_string(),
                    abilities.get(a).and_then(Value::as_i64).unwrap_or(10) as i32,
                );
            }
        }
        let creation = crate::chargen::Creation {
            ruleset: Some(cf.ruleset.clone()),
            class: Some(class.clone()),
            subclass: subclass.clone(),
            level: class_level,
            scores,
            ..Default::default()
        };
        let gen = classdata::generate(&creation, book, None);
        Ok(Self {
            class,
            cd,
            universe,
            gen,
            level: class_level,
            subclass,
            terrains,
            terrain,
        })
    }

    /// Highest spell ring the character can currently cast: the pact slot
    /// level for pact casters, else the highest non-empty slot ring.
    pub(super) fn max_castable(&self) -> i32 {
        if let Some((_, l)) = self.gen.pact {
            return l;
        }
        self.gen
            .slots
            .iter()
            .rposition(|n| *n > 0)
            .map(|i| i as i32 + 1)
            .unwrap_or(0)
    }

    /// Prepared/known limit at this level (`g.spells`).
    pub(super) fn list_cap(&self) -> Option<usize> {
        self.gen.spells.map(|(_, n)| n as usize)
    }

    pub(super) fn cantrip_cap(&self) -> Option<usize> {
        self.gen.cantrips.map(|n| n as usize)
    }

    /// Precise id resolution against the spell universe (D-9: exact id or
    /// slug; no fuzzy matching). Fails closed with the §3.9 message.
    pub(super) fn source_resolve(&self, spell: &str) -> Result<String> {
        let spell = spell.trim();
        if self.universe.is_empty() {
            bail!(
                "职业 `{}` 没有法术来源数据（职业表与授予声明都缺失）：拒绝校验（docs/SPELLCASTING.md §3.9）",
                self.class
            );
        }
        if let Some(id) = crate::chargen::map_spell_text(spell, &self.universe) {
            return Ok(id);
        }
        // Failed: give the terrain-specific errors before the generic one
        // (§3.9 Land: terrain spells only enter the universe once a terrain
        // is chosen).
        let wanted = crate::chargen::slug(spell);
        if let Some(g) = self
            .subclass
            .as_deref()
            .and_then(|s| self.cd.subclasses.get(s))
            .into_iter()
            .flat_map(|s| s.spells.iter())
            .find(|g| {
                g.terrain.is_some()
                    && g.id
                        .as_deref()
                        .is_some_and(|id| crate::chargen::slug(id) == wanted)
            })
        {
            let gterrain = g.terrain.as_deref().unwrap_or_default();
            if self.terrain.is_none() {
                bail!(
                    "「{spell}」是 {} 子职的地形法术（{gterrain}）：先 `spells terrain <地形>` 选定地形（可选：{}）",
                    self.subclass.as_deref().unwrap_or_default(),
                    self.terrains.join("、")
                );
            }
            if gterrain != self.terrain.as_deref().unwrap_or_default() {
                bail!(
                    "「{spell}」属于 {} 子职的 {gterrain} 地形授予，与当前地形 {} 不符：`spells terrain <地形>` 可切换",
                    self.subclass.as_deref().unwrap_or_default(),
                    self.terrain.as_deref().unwrap_or_default()
                );
            }
        }
        bail!(
            "「{spell}」不在 {} 的法术来源内（基础职业表/子职授予/Magical Secrets；本地数据缺失时先 `talkdnd data import`）",
            self.class
        )
    }

    /// Level of a universe id (0 = cantrip).
    pub(super) fn level_of(&self, id: &str) -> u8 {
        self.universe.get(id).copied().unwrap_or(0)
    }

    pub(super) fn cap_text(&self, n: usize, cap: Option<usize>) -> String {
        match cap {
            Some(max) => format!("{n}/{max}"),
            None => format!("{n}"),
        }
    }
}

/// Effective spellcasting ability: the class data, else the built-in SRD
/// class table (the classes-*.yaml files do not repeat it).
pub(super) fn effective_ability(cd: &classdata::ClassDef, class: &str) -> String {
    cd.spell_ability
        .clone()
        .or_else(|| {
            data::class(class)
                .and_then(|c| c.spell_ability)
                .map(str::to_string)
        })
        .unwrap_or_default()
}

/// Subclass id of a sheet: `info["subclass"]` when present, else the
/// `（<subclass>）` marker in the sheet header (same fallback as
/// `progress::subclass_of`).
pub(crate) fn subclass_of_cf(cf: &CharFile, cd: &classdata::ClassDef) -> Option<String> {
    if let Some(s) = cf.info.get("subclass") {
        let slug = crate::chargen::slug(s);
        if !slug.is_empty() {
            return Some(slug);
        }
    }
    let header = cf
        .body_md
        .lines()
        .find(|l| l.contains("**等级**") || l.to_lowercase().contains("**level**"))?;
    let lower = header.to_lowercase();
    cd.subclasses
        .keys()
        .find(|id| {
            let id = id.to_lowercase();
            lower.contains(&format!("({id})")) || lower.contains(&format!("（{id}）"))
        })
        .cloned()
}
