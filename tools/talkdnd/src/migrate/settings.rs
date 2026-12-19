use super::*;

/// Per-save table settings. They are changeable mid-game (unlike the locked
/// deviation) and every change is written to the session log.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// Read dice values, DCs and modifiers aloud. Off = narrate outcomes only;
    /// the programs still roll and log every die (`rolls.log`).
    #[serde(default = "dice_on")]
    pub dice_display: bool,
    /// How the DM narrates this table (schema 8; see [`Style`]). Older saves
    /// migrate to the defaults with the usual backup; only explicit player
    /// feedback ever changes it, never automatic inference.
    #[serde(default)]
    pub style: Style,
    /// Per-save automation switches (schema 9; see [`Automation`]). Older
    /// saves migrate to the charter defaults with the usual backup; unknown
    /// categories, levels or fields are refused when the save loads.
    #[serde(default)]
    pub automation: Automation,
    /// Per-save rule hardness tier (`tactical` | `narrative`; see [`Hardness`]).
    /// Additive default (`tactical`) keeps older saves backward-compatible
    /// without a schema bump; unknown tiers or fields fail closed on load.
    #[serde(default)]
    pub hardness: Hardness,
    /// Per-save world-tone guardrails (magic level, tech ceiling, campaign
    /// style, explicit table boundaries; see [`Tone`]). Additive default keeps
    /// older saves backward-compatible without a schema bump.
    #[serde(default)]
    pub tone: Tone,
    /// Per-save DMG optional rules toggles (flanking, massive damage, morale,
    /// spell points; all off by default). Additive default keeps older saves
    /// backward-compatible without a schema bump.
    #[serde(default, skip_serializing_if = "OptionalRules::is_default")]
    pub optional_rules: OptionalRules,
}

/// Explicit DMG optional rules toggles for a save (all default `false`).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct OptionalRules {
    #[serde(default)]
    pub flanking: bool,
    #[serde(default)]
    pub massive_damage: bool,
    #[serde(default)]
    pub morale: bool,
    #[serde(default)]
    pub spell_points: bool,
    #[serde(default)]
    pub encumbrance: bool,
}

impl OptionalRules {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn enabled_zh(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.flanking {
            out.push("flanking（夹击）");
        }
        if self.massive_damage {
            out.push("massive_damage（巨额伤害）");
        }
        if self.morale {
            out.push("morale（士气）");
        }
        if self.spell_points {
            out.push("spell_points（法术点数）");
        }
        if self.encumbrance {
            out.push("encumbrance（负重）");
        }
        out
    }

    pub fn describe_enabled(&self) -> Option<String> {
        let enabled = self.enabled_zh();
        if enabled.is_empty() {
            None
        } else {
            Some(enabled.join("、"))
        }
    }
}

/// Magic prevalence guardrail for this campaign.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum MagicLevel {
    Low,
    #[default]
    Standard,
    High,
}

impl MagicLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Standard => "standard",
            Self::High => "high",
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            Self::Low => "低魔",
            Self::Standard => "标准魔力",
            Self::High => "高魔",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "low" | "低魔" => Ok(Self::Low),
            "standard" | "标准" | "标准魔力" => Ok(Self::Standard),
            "high" | "高魔" => Ok(Self::High),
            other => bail!("魔力等级只能是 low、standard、high（收到 `{other}`）；存档未改动"),
        }
    }
}

impl fmt::Display for MagicLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for MagicLevel {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        MagicLevel::parse(&value).map_err(serde::de::Error::custom)
    }
}

/// Technology ceiling guardrail for this campaign.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TechLevel {
    #[default]
    Medieval,
    Renaissance,
    Magitech,
    Steampunk,
}

impl TechLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Medieval => "medieval",
            Self::Renaissance => "renaissance",
            Self::Magitech => "magitech",
            Self::Steampunk => "steampunk",
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            Self::Medieval => "中世纪冷兵器",
            Self::Renaissance => "文艺复兴火器",
            Self::Magitech => "魔导科技",
            Self::Steampunk => "蒸汽朋克",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "medieval" | "中世纪" | "中世纪冷兵器" => Ok(Self::Medieval),
            "renaissance" | "文艺复兴" | "文艺复兴火器" => Ok(Self::Renaissance),
            "magitech" | "魔导" | "魔导科技" => Ok(Self::Magitech),
            "steampunk" | "蒸汽朋克" => Ok(Self::Steampunk),
            other => bail!(
                "科技上限只能是 medieval、renaissance、magitech、steampunk（收到 `{other}`）；存档未改动"
            ),
        }
    }
}

impl fmt::Display for TechLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for TechLevel {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        TechLevel::parse(&value).map_err(serde::de::Error::custom)
    }
}

/// Campaign tone / genre guardrail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CampaignStyle {
    #[default]
    Heroic,
    Gritty,
    Intrigue,
    Exploration,
    Horror,
    Sandbox,
}

impl CampaignStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Heroic => "heroic",
            Self::Gritty => "gritty",
            Self::Intrigue => "intrigue",
            Self::Exploration => "exploration",
            Self::Horror => "horror",
            Self::Sandbox => "sandbox",
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            Self::Heroic => "英雄奇幻",
            Self::Gritty => "写实硬核",
            Self::Intrigue => "权谋悬疑",
            Self::Exploration => "荒野探索",
            Self::Horror => "哥特恐怖",
            Self::Sandbox => "局势沙盒",
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "heroic" | "英雄" | "英雄奇幻" => Ok(Self::Heroic),
            "gritty" | "写实" | "写实硬核" => Ok(Self::Gritty),
            "intrigue" | "权谋" | "权谋悬疑" => Ok(Self::Intrigue),
            "exploration" | "探索" | "荒野探索" => Ok(Self::Exploration),
            "horror" | "恐怖" | "哥特恐怖" => Ok(Self::Horror),
            "sandbox" | "沙盒" | "局势沙盒" => Ok(Self::Sandbox),
            other => bail!(
                "战役风格只能是 heroic、gritty、intrigue、exploration、horror、sandbox（收到 `{other}`）；存档未改动"
            ),
        }
    }
}

impl fmt::Display for CampaignStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for CampaignStyle {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        CampaignStyle::parse(&value).map_err(serde::de::Error::custom)
    }
}

fn tone_version() -> u32 {
    1
}

/// Per-save world-tone guardrails: magic level, tech ceiling, campaign style,
/// and explicit in-world boundaries so out-of-genre actions can be gently
/// refused in character without breaking table tone.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tone {
    /// On-disk schema of this block. Only version 1 is understood.
    #[serde(default = "tone_version")]
    pub version: u32,
    #[serde(default)]
    pub magic: MagicLevel,
    #[serde(default)]
    pub tech: TechLevel,
    #[serde(default)]
    pub style: CampaignStyle,
    /// Explicit world-tone guardrails (e.g. "无现代热兵器与核物理", "复活法术极度罕见").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub boundaries: Vec<String>,
}

impl Default for Tone {
    fn default() -> Self {
        Self {
            version: 1,
            magic: MagicLevel::Standard,
            tech: TechLevel::Medieval,
            style: CampaignStyle::Heroic,
            boundaries: Vec::new(),
        }
    }
}

impl Tone {
    pub const MAX_BOUNDARIES: usize = 20;

    pub fn check(&self) -> Result<()> {
        if self.version != 1 {
            bail!(
                "tone.version 只能是 1（收到 {}）；请更新 talkdnd 后再打开这个存档",
                self.version
            );
        }
        if self.boundaries.len() > Self::MAX_BOUNDARIES {
            bail!(
                "tone.boundaries 最多 {} 条（收到 {} 条）；请精简后再保存",
                Self::MAX_BOUNDARIES,
                self.boundaries.len()
            );
        }
        for rule in &self.boundaries {
            let trimmed = rule.trim();
            if trimmed.is_empty() {
                bail!("tone.boundaries 不能包含空条目；存档未改动");
            }
            if trimmed.chars().count() > 120 {
                bail!("tone.boundaries 单条最多 120 个字符；存档未改动");
            }
            if trimmed.chars().any(char::is_control) {
                bail!("tone.boundaries 不能包含控制字符；存档未改动");
            }
        }
        Ok(())
    }

    pub fn describe(&self) -> String {
        let base = format!(
            "magic={}（{}）、tech={}（{}）、style={}（{}）",
            self.magic,
            self.magic.zh(),
            self.tech,
            self.tech.zh(),
            self.style,
            self.style.zh()
        );
        if self.boundaries.is_empty() {
            base
        } else {
            format!("{base}；护栏 {} 条", self.boundaries.len())
        }
    }
}

/// The two rule hardness tiers: `tactical` (default, full grid + combat-sim
/// precision) and `narrative` (Theater of the Mind + light adjudication while
/// keeping core dice and resource logs intact).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum HardnessTier {
    #[default]
    Tactical,
    Narrative,
}

pub const HARDNESS_TIERS: [&str; 2] = ["tactical", "narrative"];

impl HardnessTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Tactical => "tactical",
            Self::Narrative => "narrative",
        }
    }

    pub fn zh(self) -> &'static str {
        match self {
            Self::Tactical => "重战术",
            Self::Narrative => "重叙事",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            Self::Tactical => "默认档：完整网格/位置/掩护与 combat-sim 精确战术结算",
            Self::Narrative => {
                "叙事档：剧场思维（zones）+ 轻量即时裁决，核心骰子与资源账本照常由程序记录"
            }
        }
    }

    pub fn parse(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "tactical" | "重战术" => Ok(Self::Tactical),
            "narrative" | "重叙事" => Ok(Self::Narrative),
            other => bail!("规则硬度只能是 tactical 或 narrative（收到 `{other}`）；存档未改动"),
        }
    }
}

impl fmt::Display for HardnessTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for HardnessTier {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        HardnessTier::parse(&value).map_err(serde::de::Error::custom)
    }
}

fn hardness_version() -> u32 {
    1
}

/// Per-save rule hardness settings: one save-wide default plus optional scene
/// and encounter overrides. Effective resolution order is
/// encounter > scene > save default.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Hardness {
    /// On-disk schema of this block. Only version 1 is understood.
    #[serde(default = "hardness_version")]
    pub version: u32,
    /// Save-wide default hardness tier (`tactical` by default).
    #[serde(default)]
    pub default: HardnessTier,
    /// Scene overrides, keyed by scene id.
    #[serde(default)]
    pub scenes: BTreeMap<String, HardnessTier>,
    /// Encounter overrides, keyed by encounter id.
    #[serde(default)]
    pub encounters: BTreeMap<String, HardnessTier>,
}

impl Default for Hardness {
    fn default() -> Self {
        Self {
            version: 1,
            default: HardnessTier::Tactical,
            scenes: BTreeMap::new(),
            encounters: BTreeMap::new(),
        }
    }
}

impl Hardness {
    /// Validate a block read from disk or built by the CLI.
    pub fn check(&self) -> Result<()> {
        if self.version != 1 {
            bail!(
                "hardness.version 只能是 1（收到 {}）；请更新 talkdnd 后再打开这个存档",
                self.version
            );
        }
        for id in self.scenes.keys() {
            check_id("场景", id)?;
        }
        for id in self.encounters.keys() {
            check_id("遭遇", id)?;
        }
        Ok(())
    }
}

fn dice_on() -> bool {
    true
}

/// The DM's narration style, one fixed value per field
/// (`LetsPlay/docs/campaign-continuity.md` §5.2). Defaults follow
/// `LetsPlay/docs/narration.md`: standard beats, standard detail, standard
/// pace, distinct companion voices and 2-4 closing options.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Style {
    /// Length of a narration beat: short | standard | long.
    #[serde(default = "style_standard")]
    pub narration: String,
    /// How much sensory and scene detail: low | standard | high.
    #[serde(default = "style_standard")]
    pub detail: String,
    /// Scene pacing: slow | standard | fast.
    #[serde(default = "style_standard")]
    pub pace: String,
    /// Companion and NPC voices: distinct | neutral.
    #[serde(default = "style_distinct")]
    pub npc_voice: String,
    /// Suggested options at the end of a scene: 2-4 | none.
    #[serde(default = "style_two_four")]
    pub options: String,
}

fn style_standard() -> String {
    "standard".into()
}

fn style_distinct() -> String {
    "distinct".into()
}

fn style_two_four() -> String {
    "2-4".into()
}

impl Default for Style {
    fn default() -> Self {
        Self {
            narration: style_standard(),
            detail: style_standard(),
            pace: style_standard(),
            npc_voice: style_distinct(),
            options: style_two_four(),
        }
    }
}

impl Style {
    /// One-line summary of the five values, e.g. for migration reports.
    pub fn describe(&self) -> String {
        format!(
            "narration={}、detail={}、pace={}、npc_voice={}、options={}",
            self.narration, self.detail, self.pace, self.npc_voice, self.options
        )
    }
}
