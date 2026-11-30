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
