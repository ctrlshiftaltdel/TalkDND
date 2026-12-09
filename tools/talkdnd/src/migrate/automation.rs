use super::*;

// ---------------------------------------------------------------------------
// Automation switches (schema 9)
// ---------------------------------------------------------------------------

/// The three fixed automation levels, weakest first: `manual`, `assisted`,
/// `auto`. `auto` performs the action without asking; `assisted` pauses and
/// asks or warns; `manual` waits for an explicit request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Manual,
    Assisted,
    Auto,
}

pub const LEVELS: [&str; 3] = ["manual", "assisted", "auto"];

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Assisted => "assisted",
            Self::Auto => "auto",
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            Self::Manual => "手动",
            Self::Assisted => "辅助",
            Self::Auto => "自动",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim() {
            "manual" => Ok(Self::Manual),
            "assisted" => Ok(Self::Assisted),
            "auto" => Ok(Self::Auto),
            other => bail!("自动化级别只能是 manual、assisted、auto（收到 `{other}`）；存档未改动"),
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for Level {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Level::parse(&value).map_err(serde::de::Error::custom)
    }
}

/// One fixed, documented automation category. The default follows the
/// charter's automation principles: no-choice resolution defaults to `auto`,
/// player choices and reactions default to `assisted` and may never be `auto`,
/// and near-limit conditions warn instead of resolving silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutomationCategory {
    pub name: &'static str,
    pub zh: &'static str,
    pub default: Level,
    /// Player-owned decisions: `auto` is refused for this category.
    pub player_owned: bool,
    pub note: &'static str,
}

pub const AUTOMATION_CATEGORIES: [AutomationCategory; 6] = [
    AutomationCategory {
        name: "resolution",
        zh: "结算",
        default: Level::Auto,
        player_owned: false,
        note: "检定、伤害、HP/资源记账等没有玩家选择的结算",
    },
    AutomationCategory {
        name: "combat",
        zh: "战斗流程",
        default: Level::Auto,
        player_owned: false,
        note: "先攻、怪物回合、条件与移动等战斗流程",
    },
    AutomationCategory {
        name: "npc",
        zh: "NPC 对话",
        default: Level::Assisted,
        player_owned: false,
        note: "NPC 的台词、语气与临场反应，DM 演绎后可被玩家打断",
    },
    AutomationCategory {
        name: "player_choice",
        zh: "玩家选择",
        default: Level::Assisted,
        player_owned: true,
        note: "属于玩家角色的决定与选项，只能询问或手动，不能自动代做",
    },
    AutomationCategory {
        name: "reaction",
        zh: "玩家反应",
        default: Level::Assisted,
        player_owned: true,
        note: "护盾术、幸运、激励、借机攻击等玩家反应，只能询问或手动",
    },
    AutomationCategory {
        name: "near_limit",
        zh: "接近上限",
        default: Level::Assisted,
        player_owned: false,
        note: "HP 见底、法术位/资源将尽、力竭或负重接近上限时先警告",
    },
];

pub fn automation_category(name: &str) -> Option<&'static AutomationCategory> {
    AUTOMATION_CATEGORIES.iter().find(|c| c.name == name)
}

fn automation_version() -> u32 {
    1
}

/// Per-save automation settings: one save-wide default per category plus
/// optional partial overrides keyed by scene id and encounter id. Effective
/// resolution order is encounter > scene > save default.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Automation {
    /// On-disk schema of this block. Only version 1 is understood.
    #[serde(default = "automation_version")]
    pub version: u32,
    /// Save-wide default level per category. Missing categories fall back to
    /// [`AutomationCategory::default`]; unknown categories and levels fail.
    #[serde(default, deserialize_with = "de_level_map")]
    pub default: BTreeMap<String, Level>,
    /// Scene overrides, keyed by scene id. Each map holds only the categories
    /// it overrides.
    #[serde(default, deserialize_with = "de_override_map")]
    pub scenes: BTreeMap<String, BTreeMap<String, Level>>,
    /// Encounter overrides, keyed by encounter id, with the same shape.
    #[serde(default, deserialize_with = "de_override_map")]
    pub encounters: BTreeMap<String, BTreeMap<String, Level>>,
}

impl Default for Automation {
    fn default() -> Self {
        let mut automation = Self {
            version: 1,
            default: BTreeMap::new(),
            scenes: BTreeMap::new(),
            encounters: BTreeMap::new(),
        };
        automation.fill_defaults();
        automation
    }
}

impl Automation {
    /// Write the charter default for every category that has no explicit
    /// save default yet. Existing values and overrides are preserved.
    pub fn fill_defaults(&mut self) {
        for category in AUTOMATION_CATEGORIES {
            self.default
                .entry(category.name.to_string())
                .or_insert(category.default);
        }
    }

    pub fn default_level(&self, category: &str) -> Level {
        self.default
            .get(category)
            .copied()
            .or_else(|| automation_category(category).map(|c| c.default))
            .unwrap_or(Level::Assisted)
    }

    /// Validate a block read from disk or built by the CLI. Unknown
    /// categories, unknown levels, illegal ids, empty override maps and
    /// `auto` on player-owned categories are refused with an actionable
    /// error; nothing is silently dropped.
    pub fn check(&self) -> Result<()> {
        if self.version != 1 {
            bail!(
                "automation.version 只能是 1（收到 {}）；请更新 talkdnd 后再打开这个存档",
                self.version
            );
        }
        check_levels("存档默认", &self.default, false)?;
        for (id, levels) in &self.scenes {
            check_id("场景", id)?;
            if levels.is_empty() {
                bail!("场景 `{id}` 的自动化覆盖为空；请删除这个覆盖或写入至少一个类别");
            }
            check_levels(&format!("场景 {id}"), levels, true)?;
        }
        for (id, levels) in &self.encounters {
            check_id("遭遇", id)?;
            if levels.is_empty() {
                bail!("遭遇 `{id}` 的自动化覆盖为空；请删除这个覆盖或写入至少一个类别");
            }
            check_levels(&format!("遭遇 {id}"), levels, true)?;
        }
        Ok(())
    }
}

fn check_levels(scope: &str, levels: &BTreeMap<String, Level>, allow_partial: bool) -> Result<()> {
    for (name, level) in levels {
        let Some(category) = automation_category(name) else {
            bail!(
                "自动化类别只能是 {}（收到 `{name}`，位置：{scope}）；存档未改动",
                AUTOMATION_CATEGORIES
                    .iter()
                    .map(|c| c.name)
                    .collect::<Vec<_>>()
                    .join("、")
            );
        };
        if category.player_owned && *level == Level::Auto {
            bail!(
                "{} 不能设为 auto：玩家选择/反应绝不能自动代做（可用 assisted 或 manual）；存档未改动",
                category.name
            );
        }
    }
    if !allow_partial && levels.is_empty() {
        // An explicitly empty save-default map is not a valid document: every
        // category has a charter default, and migration writes them all.
        bail!("automation.default 不能为空；请运行 `talkdnd migrate` 或写入六个类别");
    }
    Ok(())
}

pub(crate) fn check_id(kind: &str, id: &str) -> Result<()> {
    let trimmed = id.trim();
    let valid_len = (1..=80).contains(&trimmed.chars().count());
    let valid_chars = trimmed
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !valid_len || !valid_chars || trimmed == "." || trimmed == ".." {
        bail!("{kind} id 只能是 1-80 个字母、数字、-、_ 或 .（收到 `{id}`）；存档未改动");
    }
    Ok(())
}

fn de_level_map<'de, D>(deserializer: D) -> Result<BTreeMap<String, Level>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct LevelMapVisitor;

    impl<'de> serde::de::Visitor<'de> for LevelMapVisitor {
        type Value = BTreeMap<String, Level>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a mapping of automation category to manual/assisted/auto")
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            let mut out = BTreeMap::new();
            while let Some((name, level)) = map.next_entry::<String, Level>()? {
                if out.insert(name.clone(), level).is_some() {
                    return Err(serde::de::Error::custom(format!(
                        "自动化类别 `{name}` 重复；存档未改动"
                    )));
                }
            }
            Ok(out)
        }
    }

    deserializer.deserialize_map(LevelMapVisitor)
}

#[derive(Default)]
struct LevelMap(BTreeMap<String, Level>);

impl<'de> Deserialize<'de> for LevelMap {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        de_level_map(deserializer).map(Self)
    }
}

fn de_override_map<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, BTreeMap<String, Level>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct OverrideVisitor;

    impl<'de> serde::de::Visitor<'de> for OverrideVisitor {
        type Value = BTreeMap<String, BTreeMap<String, Level>>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a mapping of scene/encounter id to category levels")
        }

        fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            let mut out = BTreeMap::new();
            while let Some((id, levels)) = map.next_entry::<String, LevelMap>()? {
                if out.insert(id.clone(), levels.0).is_some() {
                    return Err(serde::de::Error::custom(format!(
                        "自动化覆盖 id `{id}` 重复；存档未改动"
                    )));
                }
            }
            Ok(out)
        }
    }

    deserializer.deserialize_map(OverrideVisitor)
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            dice_display: true,
            style: Style::default(),
            automation: Automation::default(),
            hardness: Hardness::default(),
            tone: Tone::default(),
            optional_rules: OptionalRules::default(),
        }
    }
}
