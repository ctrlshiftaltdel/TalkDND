//! DMG Treasure Generator (`talkdnd treasure roll`, Phase L3.2).
//!
//! - Supports 2014 DMG Ch.7 (Individual / Hoard + Magic Item Tables A–I) and
//!   2024 DMG Ch.7 (Individual / Hoard + Arcana / Armaments / Implements / Relics).
//! - All dice rolls go through `combat_sim::dice::DiceRng` and are logged to
//!   `Saves/<slot>/rolls.log`.
//! - Strict SRD boundary: built-in item tables contain only SRD-safe magic item
//!   names and generic gem/art valuations, never copyrighted DMG prose.
//! - `--into-loot` deposits rolled coins and items directly into `progress.yaml`
//!   under the shared `party` pool.

use anyhow::{bail, Result};
use clap::{Subcommand, ValueEnum};
use combat_sim::dice::DiceRng;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreasureKind {
    Individual,
    Hoard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrTier {
    Tier1, // 0-4
    Tier2, // 5-10
    Tier3, // 11-16
    Tier4, // 17+
}

impl CrTier {
    pub fn parse(raw: &str) -> Result<Self> {
        let s = raw.trim().to_ascii_lowercase();
        match s.as_str() {
            "0-4" | "0..4" | "tier1" | "1" | "0" | "1/8" | "1/4" | "1/2" | "2" | "3" | "4" => {
                Ok(Self::Tier1)
            }
            "5-10" | "5..10" | "tier2" => Ok(Self::Tier2),
            "11-16" | "11..16" | "tier3" => Ok(Self::Tier3),
            "17+" | "17-20" | "17-30" | "tier4" => Ok(Self::Tier4),
            _ => {
                if let Ok(n) = s.parse::<f64>() {
                    if n < 0.0 || !n.is_finite() {
                        bail!("CR 不能为负数：`{raw}`");
                    }
                    if n <= 4.0 {
                        Ok(Self::Tier1)
                    } else if n <= 10.0 {
                        Ok(Self::Tier2)
                    } else if n <= 16.0 {
                        Ok(Self::Tier3)
                    } else {
                        Ok(Self::Tier4)
                    }
                } else {
                    bail!(
                        "无法解析 CR `{raw}`（支持 0-4 / 5-10 / 11-16 / 17+ 或具体数字如 3、8、14）"
                    )
                }
            }
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Tier1 => "CR 0-4",
            Self::Tier2 => "CR 5-10",
            Self::Tier3 => "CR 11-16",
            Self::Tier4 => "CR 17+",
        }
    }
}

#[derive(Subcommand, Clone)]
pub enum Cmd {
    /// Roll DMG treasure (2014 Tables A–I or 2024 Arcana/Armaments/Implements/Relics)
    ///
    /// 存档启用成长协议后，本命令在写目标前取得 SAVE 锁；SAVE state 缺失、不可写、active 或 in_doubt 时以退出码 1 拒绝且不写任何目标文件。没有协议文件的存档保持既有行为，不自动初始化。
    Roll {
        /// Challenge Rating number or range (`0-4`, `5-10`, `11-16`, `17+`, or numeric CR)
        #[arg(long)]
        cr: String,
        /// `individual` or `hoard`
        #[arg(long, value_enum)]
        kind: TreasureKind,
        /// Rules edition (`auto`, `2014`, or `2024`)
        #[arg(long, default_value = "auto")]
        edition: String,
        /// Deposit rolled coins and items into `progress.yaml` (`party` pool)
        #[arg(long)]
        into_loot: bool,
        /// Optional deterministic seed (for tests/replays; overrides global --seed)
        #[arg(long)]
        seed: Option<u64>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RolledCoins {
    pub cp: i64,
    pub sp: i64,
    pub ep: i64,
    pub gp: i64,
    pub pp: i64,
}

impl RolledCoins {
    pub fn total_cp(&self) -> i64 {
        crate::progress::to_cp(self.pp, self.gp, self.ep, self.sp, self.cp)
    }

    pub fn display(&self) -> String {
        let mut parts = Vec::new();
        if self.pp > 0 {
            parts.push(format!("{} pp", self.pp));
        }
        if self.gp > 0 {
            parts.push(format!("{} gp", self.gp));
        }
        if self.ep > 0 {
            parts.push(format!("{} ep", self.ep));
        }
        if self.sp > 0 {
            parts.push(format!("{} sp", self.sp));
        }
        if self.cp > 0 {
            parts.push(format!("{} cp", self.cp));
        }
        if parts.is_empty() {
            "0 cp".to_string()
        } else {
            parts.join(", ")
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TreasureResult {
    pub edition: String,
    pub cr_tier: String,
    pub kind: TreasureKind,
    pub coins: RolledCoins,
    pub valuables: Vec<String>,
    pub magic_items: Vec<String>,
    pub table_notes: Vec<String>,
    pub deposited_into_loot: bool,
}

fn roll_nd(rng: &mut dyn DiceRng, count: u32, sides: u32) -> i64 {
    let mut sum = 0i64;
    for _ in 0..count {
        sum += rng.roll_die(sides) as i64;
    }
    sum
}

// SRD-only magic item names (2014 Tables A–I).
const TABLE_A_SRD: &[&str] = &[
    "Potion of Healing",
    "Spell Scroll (Cantrip)",
    "Potion of Climbing",
    "Spell Scroll (1st Level)",
    "Spell Scroll (2nd Level)",
    "Potion of Greater Healing",
    "Bag of Holding",
    "Driftglobe",
];
const TABLE_B_SRD: &[&str] = &[
    "Potion of Greater Healing",
    "Potion of Fire Breath",
    "Potion of Resistance",
    "Ammunition +1",
    "Potion of Animal Friendship",
    "Potion of Hill Giant Strength",
    "Spell Scroll (2nd Level)",
    "Spell Scroll (3rd Level)",
    "Bag of Holding",
    "Goggles of Night",
    "Immovable Rod",
    "Lantern of Revealing",
    "Mithral Armor",
    "Ring of Swimming",
    "Wand of Magic Detection",
    "Wand of Secrets",
];
const TABLE_C_SRD: &[&str] = &[
    "Potion of Superior Healing",
    "Spell Scroll (4th Level)",
    "Ammunition +2",
    "Potion of Clairvoyance",
    "Potion of Diminution",
    "Potion of Gaseous Form",
    "Potion of Frost Giant Strength",
    "Potion of Heroism",
    "Potion of Invulnerability",
    "Spell Scroll (5th Level)",
    "Chime of Opening",
    "Horseshoes of Speed",
    "Necklace of Fireballs",
    "Periapt of Health",
];
const TABLE_D_SRD: &[&str] = &[
    "Potion of Supreme Healing",
    "Potion of Invisibility",
    "Potion of Speed",
    "Spell Scroll (6th Level)",
    "Spell Scroll (7th Level)",
    "Ammunition +3",
    "Oil of Sharpness",
    "Potion of Flying",
    "Potion of Cloud Giant Strength",
    "Spell Scroll (8th Level)",
    "Bag of Devouring",
    "Portable Hole",
];
const TABLE_E_SRD: &[&str] = &[
    "Spell Scroll (8th Level)",
    "Potion of Storm Giant Strength",
    "Potion of Supreme Healing",
    "Spell Scroll (9th Level)",
    "Universal Solvent",
    "Arrow of Slaying",
    "Sovereign Glue",
];
const TABLE_F_SRD: &[&str] = &[
    "Weapon +1",
    "Shield +1",
    "Sentinel Shield",
    "Boots of Elvenkind",
    "Boots of Striding and Springing",
    "Bracers of Archery",
    "Brooch of Shielding",
    "Broom of Flying",
    "Cloak of Elvenkind",
    "Cloak of Protection",
    "Gauntlets of Ogre Power",
    "Hat of Disguise",
    "Javelin of Lightning",
    "Pearl of Power",
    "Slippers of Spider Climbing",
    "Wand of Magic Missiles",
    "Wand of the War Mage +1",
    "Winged Boots",
];
const TABLE_G_SRD: &[&str] = &[
    "Weapon +2",
    "Adamantine Armor",
    "Amulet of Health",
    "Belt of Dwarvenkind",
    "Belt of Hill Giant Strength",
    "Boots of Levitation",
    "Boots of Speed",
    "Bracers of Defense",
    "Cloak of Displacement",
    "Cloak of the Bat",
    "Flame Tongue",
    "Ring of Protection",
    "Ring of Spell Storing",
    "Ring of Evasion",
    "Ring of Resistance",
    "Shield +2",
    "Staff of Healing",
    "Sun Blade",
    "Wand of Fireballs",
    "Wand of Lightning Bolts",
];
const TABLE_H_SRD: &[&str] = &[
    "Weapon +3",
    "Amulet of the Planes",
    "Carpet of Flying",
    "Cloak of Arachnida",
    "Crystal Ball",
    "Dancing Sword",
    "Dwarven Plate",
    "Frost Brand",
    "Helm of Brilliance",
    "Manual of Bodily Health",
    "Manual of Quickness of Action",
    "Ring of Regeneration",
    "Ring of Telekinesis",
    "Robe of Stars",
    "Rod of Absorption",
    "Shield +3",
    "Staff of Fire",
    "Staff of Power",
    "Wand of Polymorph",
];
const TABLE_I_SRD: &[&str] = &[
    "Defender",
    "Hammer of Thunderbolts",
    "Luck Blade",
    "Sword of Answering",
    "Holy Avenger",
    "Ring of Djinni Summoning",
    "Ring of Invisibility",
    "Ring of Spell Turning",
    "Rod of Lordly Might",
    "Staff of the Magi",
    "Vorpal Sword",
    "Belt of Storm Giant Strength",
    "Cloak of Invisibility",
    "Robe of the Archmagi",
    "Sphere of Annihilation",
    "Talisman of Pure Good",
];

// 2024 DMG Ch.7 themed SRD pools (Arcana / Armaments / Implements / Relics).
const THEME_ARCANA_LOW: &[&str] = &[
    "Spell Scroll (1st Level)",
    "Spell Scroll (2nd Level)",
    "Wand of Magic Detection",
    "Wand of Magic Missiles",
    "Pearl of Power",
    "Wand of the War Mage +1",
];
const THEME_ARCANA_HIGH: &[&str] = &[
    "Ring of Spell Storing",
    "Wand of Fireballs",
    "Staff of Power",
    "Crystal Ball",
    "Robe of the Archmagi",
    "Staff of the Magi",
];
const THEME_ARMAMENTS_LOW: &[&str] = &[
    "Weapon +1",
    "Shield +1",
    "Ammunition +1",
    "Mithral Armor",
    "Javelin of Lightning",
    "Sentinel Shield",
];
const THEME_ARMAMENTS_HIGH: &[&str] = &[
    "Weapon +2",
    "Flame Tongue",
    "Sun Blade",
    "Shield +2",
    "Weapon +3",
    "Holy Avenger",
    "Vorpal Sword",
];
const THEME_IMPLEMENTS_LOW: &[&str] = &[
    "Bag of Holding",
    "Cloak of Protection",
    "Boots of Elvenkind",
    "Goggles of Night",
    "Immovable Rod",
    "Winged Boots",
];
const THEME_IMPLEMENTS_HIGH: &[&str] = &[
    "Cloak of Displacement",
    "Bracers of Defense",
    "Portable Hole",
    "Carpet of Flying",
    "Robe of Stars",
    "Cloak of Invisibility",
];
const THEME_RELICS_LOW: &[&str] = &[
    "Potion of Healing",
    "Potion of Greater Healing",
    "Brooch of Shielding",
    "Periapt of Health",
    "Amulet of Proof against Detection and Location",
];
const THEME_RELICS_HIGH: &[&str] = &[
    "Amulet of Health",
    "Staff of Healing",
    "Ring of Regeneration",
    "Helm of Brilliance",
    "Talisman of Pure Good",
];

fn pick<'a>(rng: &mut dyn DiceRng, pool: &'a [&'a str]) -> &'a str {
    let idx = (rng.roll_die(pool.len() as u32) - 1) as usize;
    pool[idx]
}

fn roll_2014(tier: CrTier, kind: TreasureKind, rng: &mut dyn DiceRng) -> TreasureResult {
    let mut coins = RolledCoins::default();
    let mut valuables = Vec::new();
    let mut magic_items = Vec::new();
    let mut table_notes = Vec::new();

    match kind {
        TreasureKind::Individual => {
            let d100 = rng.roll_die(100);
            table_notes.push(format!("2014 Individual ({}) d100={d100}", tier.label()));
            match tier {
                CrTier::Tier1 => match d100 {
                    1..=30 => coins.cp = roll_nd(rng, 5, 6),
                    31..=60 => coins.sp = roll_nd(rng, 4, 6),
                    61..=70 => coins.ep = roll_nd(rng, 3, 6),
                    71..=95 => coins.gp = roll_nd(rng, 3, 6),
                    _ => coins.pp = roll_nd(rng, 1, 6),
                },
                CrTier::Tier2 => match d100 {
                    1..=30 => {
                        coins.cp = roll_nd(rng, 4, 6) * 100;
                        coins.ep = roll_nd(rng, 1, 6) * 10;
                    }
                    31..=60 => {
                        coins.sp = roll_nd(rng, 6, 6) * 10;
                        coins.gp = roll_nd(rng, 2, 6) * 10;
                    }
                    61..=70 => {
                        coins.ep = roll_nd(rng, 3, 6) * 10;
                        coins.gp = roll_nd(rng, 2, 6) * 10;
                    }
                    71..=95 => coins.gp = roll_nd(rng, 4, 6) * 10,
                    _ => {
                        coins.gp = roll_nd(rng, 2, 6) * 10;
                        coins.pp = roll_nd(rng, 3, 6);
                    }
                },
                CrTier::Tier3 => match d100 {
                    1..=20 => {
                        coins.sp = roll_nd(rng, 4, 6) * 100;
                        coins.gp = roll_nd(rng, 1, 6) * 100;
                    }
                    21..=35 => {
                        coins.ep = roll_nd(rng, 1, 6) * 100;
                        coins.gp = roll_nd(rng, 1, 6) * 100;
                    }
                    36..=75 => {
                        coins.gp = roll_nd(rng, 2, 6) * 100;
                        coins.pp = roll_nd(rng, 1, 6) * 10;
                    }
                    _ => {
                        coins.gp = roll_nd(rng, 2, 6) * 100;
                        coins.pp = roll_nd(rng, 2, 6) * 10;
                    }
                },
                CrTier::Tier4 => match d100 {
                    1..=15 => {
                        coins.ep = roll_nd(rng, 2, 6) * 1000;
                        coins.gp = roll_nd(rng, 8, 6) * 100;
                    }
                    16..=55 => {
                        coins.gp = roll_nd(rng, 1, 6) * 1000;
                        coins.pp = roll_nd(rng, 1, 6) * 100;
                    }
                    _ => {
                        coins.gp = roll_nd(rng, 1, 6) * 1000;
                        coins.pp = roll_nd(rng, 2, 6) * 100;
                    }
                },
            }
        }
        TreasureKind::Hoard => {
            let d100 = rng.roll_die(100);
            table_notes.push(format!("2014 Hoard ({}) d100={d100}", tier.label()));
            match tier {
                CrTier::Tier1 => {
                    coins.cp = roll_nd(rng, 6, 6) * 100;
                    coins.sp = roll_nd(rng, 3, 6) * 100;
                    coins.gp = roll_nd(rng, 2, 6) * 10;
                    if d100 >= 7 {
                        let gems = roll_nd(rng, 2, 6);
                        valuables.push(format!("{gems} × 10 gp gemstones"));
                    }
                    let (tbl_name, pool, count) = match d100 {
                        1..=36 => ("none", &[][..], 0),
                        37..=60 => ("Table A", TABLE_A_SRD, roll_nd(rng, 1, 6) as usize),
                        61..=75 => ("Table B", TABLE_B_SRD, roll_nd(rng, 1, 4) as usize),
                        76..=85 => ("Table C", TABLE_C_SRD, roll_nd(rng, 1, 4) as usize),
                        86..=97 => ("Table F", TABLE_F_SRD, roll_nd(rng, 1, 4) as usize),
                        _ => ("Table G", TABLE_G_SRD, 1),
                    };
                    if count > 0 {
                        table_notes.push(format!("Magic Item {tbl_name} ×{count}"));
                        for _ in 0..count {
                            magic_items.push(pick(rng, pool).to_string());
                        }
                    }
                }
                CrTier::Tier2 => {
                    coins.cp = roll_nd(rng, 2, 6) * 100;
                    coins.sp = roll_nd(rng, 2, 6) * 1000;
                    coins.gp = roll_nd(rng, 6, 6) * 100;
                    coins.pp = roll_nd(rng, 3, 6) * 10;
                    if d100 >= 5 {
                        let arts = roll_nd(rng, 2, 4);
                        valuables.push(format!("{arts} × 25 gp art objects"));
                    }
                    let (tbl_name, pool, count) = match d100 {
                        1..=28 => ("none", &[][..], 0),
                        29..=44 => ("Table A", TABLE_A_SRD, roll_nd(rng, 1, 6) as usize),
                        45..=63 => ("Table B", TABLE_B_SRD, roll_nd(rng, 1, 4) as usize),
                        64..=74 => ("Table C", TABLE_C_SRD, roll_nd(rng, 1, 4) as usize),
                        75..=80 => ("Table D", TABLE_D_SRD, 1),
                        81..=94 => ("Table F", TABLE_F_SRD, roll_nd(rng, 1, 4) as usize),
                        95..=98 => ("Table G", TABLE_G_SRD, roll_nd(rng, 1, 4) as usize),
                        _ => ("Table H", TABLE_H_SRD, 1),
                    };
                    if count > 0 {
                        table_notes.push(format!("Magic Item {tbl_name} ×{count}"));
                        for _ in 0..count {
                            magic_items.push(pick(rng, pool).to_string());
                        }
                    }
                }
                CrTier::Tier3 => {
                    coins.gp = roll_nd(rng, 4, 6) * 1000;
                    coins.pp = roll_nd(rng, 5, 6) * 100;
                    if d100 >= 4 {
                        let gems = roll_nd(rng, 3, 6);
                        valuables.push(format!("{gems} × 500 gp gemstones"));
                    }
                    let (tbl_name, pool, count) = match d100 {
                        1..=15 => ("none", &[][..], 0),
                        16..=29 => ("Table A+B", TABLE_B_SRD, roll_nd(rng, 1, 4) as usize),
                        30..=50 => ("Table C", TABLE_C_SRD, roll_nd(rng, 1, 6) as usize),
                        51..=66 => ("Table D", TABLE_D_SRD, roll_nd(rng, 1, 4) as usize),
                        67..=74 => ("Table E", TABLE_E_SRD, 1),
                        75..=82 => ("Table G", TABLE_G_SRD, roll_nd(rng, 1, 4) as usize),
                        83..=92 => ("Table H", TABLE_H_SRD, roll_nd(rng, 1, 4) as usize),
                        _ => ("Table I", TABLE_I_SRD, 1),
                    };
                    if count > 0 {
                        table_notes.push(format!("Magic Item {tbl_name} ×{count}"));
                        for _ in 0..count {
                            magic_items.push(pick(rng, pool).to_string());
                        }
                    }
                }
                CrTier::Tier4 => {
                    coins.gp = roll_nd(rng, 12, 6) * 1000;
                    coins.pp = roll_nd(rng, 8, 6) * 1000;
                    if d100 >= 3 {
                        let gems = roll_nd(rng, 3, 6);
                        valuables.push(format!("{gems} × 1000 gp gemstones"));
                    }
                    let (tbl_name, pool, count) = match d100 {
                        1..=14 => ("Table C", TABLE_C_SRD, roll_nd(rng, 1, 8) as usize),
                        15..=46 => ("Table D", TABLE_D_SRD, roll_nd(rng, 1, 6) as usize),
                        47..=68 => ("Table E", TABLE_E_SRD, roll_nd(rng, 1, 6) as usize),
                        69..=72 => ("Table G", TABLE_G_SRD, roll_nd(rng, 1, 4) as usize),
                        73..=80 => ("Table H", TABLE_H_SRD, roll_nd(rng, 1, 4) as usize),
                        _ => ("Table I", TABLE_I_SRD, roll_nd(rng, 1, 4) as usize),
                    };
                    table_notes.push(format!("Magic Item {tbl_name} ×{count}"));
                    for _ in 0..count {
                        magic_items.push(pick(rng, pool).to_string());
                    }
                }
            }
        }
    }

    TreasureResult {
        edition: "2014".to_string(),
        cr_tier: tier.label().to_string(),
        kind,
        coins,
        valuables,
        magic_items,
        table_notes,
        deposited_into_loot: false,
    }
}

fn roll_2024(tier: CrTier, kind: TreasureKind, rng: &mut dyn DiceRng) -> TreasureResult {
    let mut coins = RolledCoins::default();
    let mut valuables = Vec::new();
    let mut magic_items = Vec::new();
    let mut table_notes = Vec::new();

    match kind {
        TreasureKind::Individual => {
            table_notes.push(format!("2024 Individual ({})", tier.label()));
            match tier {
                CrTier::Tier1 => coins.gp = roll_nd(rng, 3, 6),
                CrTier::Tier2 => coins.gp = roll_nd(rng, 2, 8) * 10,
                CrTier::Tier3 => coins.pp = roll_nd(rng, 2, 10) * 10,
                CrTier::Tier4 => coins.pp = roll_nd(rng, 2, 8) * 100,
            }
        }
        TreasureKind::Hoard => {
            table_notes.push(format!("2024 Hoard ({})", tier.label()));
            let (item_count, high_tier) = match tier {
                CrTier::Tier1 => {
                    coins.gp = roll_nd(rng, 2, 4) * 100;
                    valuables.push(format!("{} × 10 gp gemstones", roll_nd(rng, 1, 6)));
                    ((roll_nd(rng, 1, 4) - 1).max(1) as usize, false)
                }
                CrTier::Tier2 => {
                    coins.gp = roll_nd(rng, 8, 10) * 100;
                    valuables.push(format!("{} × 50 gp gemstones", roll_nd(rng, 2, 4)));
                    (roll_nd(rng, 1, 3) as usize, false)
                }
                CrTier::Tier3 => {
                    coins.gp = roll_nd(rng, 8, 8) * 1000;
                    valuables.push(format!("{} × 250 gp art objects", roll_nd(rng, 2, 4)));
                    (roll_nd(rng, 1, 4) as usize, true)
                }
                CrTier::Tier4 => {
                    coins.gp = roll_nd(rng, 6, 10) * 10000;
                    valuables.push(format!("{} × 1000 gp gemstones", roll_nd(rng, 2, 6)));
                    (roll_nd(rng, 1, 6) as usize, true)
                }
            };
            for _ in 0..item_count {
                let theme_roll = rng.roll_die(4);
                let (theme_name, pool) = match (theme_roll, high_tier) {
                    (1, false) => ("Arcana", THEME_ARCANA_LOW),
                    (1, true) => ("Arcana", THEME_ARCANA_HIGH),
                    (2, false) => ("Armaments", THEME_ARMAMENTS_LOW),
                    (2, true) => ("Armaments", THEME_ARMAMENTS_HIGH),
                    (3, false) => ("Implements", THEME_IMPLEMENTS_LOW),
                    (3, true) => ("Implements", THEME_IMPLEMENTS_HIGH),
                    (_, false) => ("Relics", THEME_RELICS_LOW),
                    (_, true) => ("Relics", THEME_RELICS_HIGH),
                };
                let picked = pick(rng, pool);
                table_notes.push(format!("2024 Theme {theme_name} → {picked}"));
                magic_items.push(picked.to_string());
            }
        }
    }

    TreasureResult {
        edition: "2024".to_string(),
        cr_tier: tier.label().to_string(),
        kind,
        coins,
        valuables,
        magic_items,
        table_notes,
        deposited_into_loot: false,
    }
}

pub fn run(save: &Path, cmd: Cmd, global_seed: Option<u64>) -> Result<String> {
    match cmd {
        Cmd::Roll {
            cr,
            kind,
            edition,
            into_loot,
            seed,
            json,
        } => {
            let tier = CrTier::parse(&cr)?;
            let eff_edition = match edition.trim().to_ascii_lowercase().as_str() {
                "auto" => crate::save::edition(save).unwrap_or_else(|_| "2024".to_string()),
                "2014" | "5e" | "5e-srd" | "5e-full" => "2014".to_string(),
                "2024" | "5.5e" | "5.5e-srd" | "5.5e-full" => "2024".to_string(),
                other => bail!("未知的规则版本 `{other}`（支持 auto | 2014 | 2024）"),
            };
            let eff_seed = seed.or(global_seed);
            let mut rng: Box<dyn DiceRng> = match eff_seed {
                Some(s) => Box::new(combat_sim::dice::seeded_rng(s)),
                None => Box::new(combat_sim::dice::step_rng()),
            };
            let seeded = eff_seed.is_some();

            let mut result = if eff_edition == "2014" {
                roll_2014(tier, kind, rng.as_mut())
            } else {
                roll_2024(tier, kind, rng.as_mut())
            };

            let summary = format!(
                "{} {} {:?}: coins={}, valuables=[{}], magic_items=[{}]",
                result.edition,
                result.cr_tier,
                result.kind,
                result.coins.display(),
                result.valuables.join("; "),
                result.magic_items.join("; ")
            );
            crate::rolls::append(save, "DM", "宝藏生成", &summary, seeded)?;

            if into_loot {
                let mut all_items = result.valuables.clone();
                all_items.extend(result.magic_items.clone());
                let total_cp = result.coins.total_cp();
                crate::progress::loot(
                    save,
                    crate::progress::LootOp::Add {
                        to: crate::progress::PARTY,
                        cp: total_cp,
                        items: &all_items,
                    },
                    Some(&format!(
                        "宝藏生成（{} {} {:?}）",
                        result.edition, result.cr_tier, result.kind
                    )),
                )?;
                result.deposited_into_loot = true;
            }

            if json {
                Ok(serde_json::to_string_pretty(&result)?)
            } else {
                let mut lines = vec![
                    format!(
                        "宝藏生成（{} DMG | {} | {}）：",
                        result.edition,
                        result.cr_tier,
                        match result.kind {
                            TreasureKind::Individual => "个体宝藏",
                            TreasureKind::Hoard => "宝藏堆",
                        }
                    ),
                    format!("- 货币：{}", result.coins.display()),
                ];
                if !result.valuables.is_empty() {
                    lines.push(format!("- 宝石/艺术品：{}", result.valuables.join("；")));
                }
                if !result.magic_items.is_empty() {
                    lines.push(format!(
                        "- 魔法物品（SRD）：{}",
                        result.magic_items.join("；")
                    ));
                }
                if !result.table_notes.is_empty() {
                    lines.push(format!("- 掷表记录：{}", result.table_notes.join(" | ")));
                }
                if result.deposited_into_loot {
                    lines.push("- 已入账至 `progress.yaml` 公共池（`party`）。".to_string());
                }
                Ok(lines.join("\n"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_save(tag: &str, ruleset: &str) -> PathBuf {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("talkdnd-treasure-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("Sessions")).unwrap();
        fs::create_dir_all(dir.join("combat")).unwrap();
        fs::write(dir.join("Sessions/s1.md"), "# log\n").unwrap();
        fs::write(
            dir.join("combat/campaign.yaml"),
            format!("ruleset: \"{ruleset}\"\n"),
        )
        .unwrap();
        dir
    }

    #[test]
    fn rolls_2014_and_2024_hoards_and_deposits_into_loot() {
        let dir24 = temp_save("h2024", "5.5e-srd");
        let out = run(
            &dir24,
            Cmd::Roll {
                cr: "5-10".into(),
                kind: TreasureKind::Hoard,
                edition: "auto".into(),
                into_loot: true,
                seed: Some(123),
                json: true,
            },
            None,
        )
        .unwrap();
        let parsed: TreasureResult = serde_json::from_str(&out).unwrap();
        assert_eq!(parsed.edition, "2024");
        assert!(parsed.coins.total_cp() > 0);
        assert!(!parsed.magic_items.is_empty());
        assert!(parsed.deposited_into_loot);

        let progress = crate::progress::Progress::load(&dir24).unwrap();
        let party = &progress.purses[crate::progress::PARTY];
        assert_eq!(party.cp, parsed.coins.total_cp());
        assert!(!party.items.is_empty());

        let rolls = crate::rolls::last(&dir24, None);
        assert!(rolls.iter().any(|l| l.contains("宝藏生成")));

        // 2014 hoard
        let dir14 = temp_save("h2014", "5e-srd");
        let out14 = run(
            &dir14,
            Cmd::Roll {
                cr: "14".into(),
                kind: TreasureKind::Hoard,
                edition: "auto".into(),
                into_loot: false,
                seed: Some(99),
                json: true,
            },
            None,
        )
        .unwrap();
        let parsed14: TreasureResult = serde_json::from_str(&out14).unwrap();
        assert_eq!(parsed14.edition, "2014");
        assert_eq!(parsed14.cr_tier, "CR 11-16");
        assert!(!parsed14.deposited_into_loot);
        assert!(!crate::progress::Progress::path(&dir14).exists());

        let _ = fs::remove_dir_all(&dir24);
        let _ = fs::remove_dir_all(&dir14);
    }

    #[test]
    fn invalid_cr_fails_closed_without_writing_logs() {
        let dir = temp_save("badcr", "5.5e-srd");
        let err = run(
            &dir,
            Cmd::Roll {
                cr: "not-a-cr".into(),
                kind: TreasureKind::Individual,
                edition: "2024".into(),
                into_loot: true,
                seed: Some(1),
                json: false,
            },
            None,
        )
        .unwrap_err();
        assert!(err.to_string().contains("无法解析 CR"), "{err}");
        assert!(crate::rolls::last(&dir, None).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
