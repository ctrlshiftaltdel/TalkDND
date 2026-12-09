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
