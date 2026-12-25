//! Transition-gate writer registry (`Class`, `Cli`, `Writer`, `WRITERS`).

/// How an entry relates to the advancement protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Reads the save only. Allowed, and the caller must not run its
    /// post-command audit write while the protocol is present.
    ReadOnly,
    /// Writes only control metadata (the secret-term cache, `start`'s
    /// `digest.md`/`.cache`). Allowed: no SAVE lock, never part of the user
    /// data backup.
    ControlMetadata,
    /// Creates a brand-new save slot. It cannot write an existing save, so the
    /// gate does not apply.
    NewSave,
    /// Writes save content through an entry that has adopted the SAVE lock.
    /// The transition gate allows it; the owning CLI must acquire the SAVE
    /// lock ([`open`] + [`AdvancementLock::check_ordinary_write`]) before
    /// writing and fail closed if the lock is unavailable.
    AdoptedWrite,
    /// Writes save content through an entry that has not adopted the protocol.
    /// Refused (exit code 1) whenever the save has a control file.
    UnadoptedWrite,
}

impl Class {
    /// True when the transition gate itself will not refuse the entry.
    ///
    /// [`Class::AdoptedWrite`] is allowed here; the owning CLI still has to
    /// acquire the SAVE lock before writing.
    pub fn allowed_under_protocol(self) -> bool {
        !matches!(self, Class::UnadoptedWrite)
    }
}

// ----------------------------------------------------------------- registry ----

/// Which binary an entry belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Talkdnd,
    CombatSim,
}

impl Cli {
    /// The binary name used in messages and documentation.
    pub fn binary(self) -> &'static str {
        match self {
            Cli::Talkdnd => "talkdnd",
            Cli::CombatSim => "combat-sim",
        }
    }
}

/// One save-writing (or read-only) entry, as recorded in
/// `docs/ADVANCEMENT-WRITER-INVENTORY.md` §2.
///
/// The registry is the single source of truth both CLIs are tested against:
/// every row names the CLI form, the code location, the write targets, the
/// gate class and the reason for that class. `argv` is a representative
/// invocation used by the synthetic tests; the `{save}` token is replaced with
/// the absolute save directory.
#[derive(Debug, Clone, Copy)]
pub struct Writer {
    /// Owning binary.
    pub cli: Cli,
    /// Stable registry id, also used in the refusal message.
    pub entry: &'static str,
    /// CLI form(s) covered by this row.
    pub command: &'static str,
    /// Code location (file and function) at this head.
    pub location: &'static str,
    /// Save-relative write targets.
    pub targets: &'static str,
    /// Gate class.
    pub class: Class,
    /// Why the row has that class (read-only basis, write reason).
    pub basis: &'static str,
    /// Representative invocation; `{save}` is replaced by the save directory.
    pub argv: &'static [&'static str],
}

macro_rules! writer {
    ($cli:ident, $entry:literal, $command:literal, $location:literal, $targets:literal, $class:ident, $basis:literal, $argv:expr) => {
        Writer {
            cli: Cli::$cli,
            entry: $entry,
            command: $command,
            location: $location,
            targets: $targets,
            class: Class::$class,
            basis: $basis,
            argv: $argv,
        }
    };
}

/// Every entry the transition gate knows about, for both CLIs.
///
/// Rows mirror `docs/ADVANCEMENT-WRITER-INVENTORY.md` §2 one-for-one; the
/// inventory table is the prose copy of this list.
pub static WRITERS: &[Writer] = &[
    // ---------------------------------------------------------- talkdnd ----
    writer!(
        Talkdnd,
        "talkdnd:start",
        "talkdnd start",
        "lib.rs::dispatch Cmd::Start; start.rs::digest",
        "save-meta.yaml, sheets/*.yaml, combat/campaign.yaml, digest.md, .cache/, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): user-data and migration writes take the SAVE lock before any target is written; digest.md/.cache are control metadata and do not take SAVE themselves, but are not written when the lock is unavailable",
        &["start", "--no-pdf2md"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:new",
        "talkdnd new",
        "lib.rs::new_save",
        "new Saves/<slot>/ tree",
        NewSave,
        "creates a new slot; an existing save with the protocol is never written",
        &["new", "--date", "2031-01-01"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:migrate",
        "talkdnd migrate (without --dry-run)",
        "lib.rs::dispatch Cmd::Migrate; save.rs::migrate_ruleset; migrate.rs::ensure",
        "combat/campaign.yaml, save-meta.yaml, sheets/*.yaml, Characters/, Saves/_backups/, Sessions/*.md, integrity.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing; then checkpoint .talkdnd.lock, then integrity; fails closed when the lock is unavailable",
        &["migrate"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:migrate-dry-run",
        "talkdnd migrate --dry-run",
        "lib.rs::dispatch Cmd::Migrate; migrate.rs::ensure(dry_run)",
        "none",
        ReadOnly,
        "dry-run branch only reports; writes no backup and migrates nothing; whole-CLI run is tree-identical under the protocol (no SAVE lock)",
        &["migrate", "--dry-run"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:level-up",
        "talkdnd level-up <who> (structured and Markdown paths)",
        "lib.rs::dispatch Cmd::LevelUp; progress.rs::level_up",
        "sheets/<id>.yaml, combat/party-state.yaml, Characters/*.md, progress.yaml, Sessions/*.md, rolls.log",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["level-up", "aria"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:xp-add",
        "talkdnd xp add",
        "lib.rs::dispatch Cmd::Xp; progress.rs::xp_add",
        "progress.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["xp", "add", "10", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:xp-show",
        "talkdnd xp show",
        "lib.rs::dispatch Cmd::Xp; progress.rs::xp_show",
        "none",
        ReadOnly,
        "reads sheets and progress.yaml only",
        &["xp", "show"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:loot",
        "talkdnd loot add|spend|give|split",
        "lib.rs::dispatch Cmd::Loot; progress.rs::loot",
        "progress.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["loot", "add", "--gp", "1", "probe", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:loot-show",
        "talkdnd loot show",
        "lib.rs::dispatch Cmd::Loot; progress.rs::loot_show",
        "none",
        ReadOnly,
        "reads progress.yaml only",
        &["loot", "show"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:scene",
        "talkdnd scene <name>",
        "lib.rs::dispatch Cmd::Scene; known.rs::scene_change; progress.rs::set_scene",
        "progress.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["scene", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:char",
        "talkdnd char <who> <op> (every op except the plain spells view)",
        "lib.rs::dispatch Cmd::Char; charsheet.rs::run; charsheet.rs::commit",
        "sheets/<id>.yaml, combat/party-state.yaml, Characters/*.md, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["char", "aria", "damage", "1"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:char-spells-read",
        "talkdnd char <who> spells (plain view)",
        "lib.rs::dispatch Cmd::Char; charsheet.rs::run (early spells_view return)",
        "none",
        ReadOnly,
        "returns before commit(); adopt/sync/terrain are not part of this view",
        &["char", "aria", "spells"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:chargen-state",
        "talkdnd chargen roll|array|pointbuy|assign|asi|set",
        "lib.rs::chargen_cmd; chargen.rs::store",
        "chargen.json, Sessions/*.md, rolls.log",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["chargen", "array"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:chargen-sheet",
        "talkdnd chargen sheet",
        "lib.rs::chargen_cmd; charsheet.rs::from_chargen; lib.rs::add_to_party",
        "Characters/<id>.md, combat/campaign.yaml, sheets/<id>.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["chargen", "sheet"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:chargen-confirm",
        "talkdnd chargen confirm",
        "lib.rs::chargen_cmd; progress.rs::loot; chargen.rs::store",
        "progress.yaml, Sessions/*.md, chargen.json",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["chargen", "confirm"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:chargen-status",
        "talkdnd chargen status",
        "lib.rs::chargen_cmd ChargenCmd::Status",
        "none",
        ReadOnly,
        "prints the creation state and returns before chargen::store",
        &["chargen", "status"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:chargen-validate",
        "talkdnd chargen validate",
        "lib.rs::chargen_cmd ChargenCmd::Validate",
        "none",
        ReadOnly,
        "validates in memory and returns before chargen::store",
        &["chargen", "validate"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:companion-random",
        "talkdnd companion random / talkdnd npc random",
        "lib.rs::npc_cmd NpcCmd::Random",
        "npc-drafts/<n>.json, rolls.log, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["companion", "random", "--count", "1"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:companion-sheet",
        "talkdnd companion sheet / talkdnd npc sheet",
        "lib.rs::npc_cmd NpcCmd::Sheet; lib.rs::add_to_party",
        "Characters/<id>.md, combat/campaign.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["companion", "sheet", "1", "--name", "Probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:check",
        "talkdnd check [<who> <what>]",
        "lib.rs::dispatch Cmd::Check; audit.rs::audit; check.rs::run",
        "integrity.yaml, rolls.log, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): may create integrity.yaml and a baseline, and a real check also logs; takes SAVE before those writes, then the integrity lock; fails closed and writes nothing when the lock is unavailable",
        &["check"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:check-group",
        "talkdnd check group <what> --dc <N>",
        "lib.rs::dispatch Cmd::Check; audit.rs::audit; check.rs::run_group",
        "integrity.yaml, rolls.log, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): may create integrity.yaml and a baseline, and logs the group roll; takes SAVE before those writes, then the integrity lock; fails closed and writes nothing when the lock is unavailable",
        &["check", "group", "perception", "--dc", "12"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:check-passive",
        "talkdnd check passive",
        "lib.rs::dispatch Cmd::Check; check.rs::run_passive",
        "none",
        ReadOnly,
        "reads character sheets only; whole-CLI run is tree-identical under the protocol (no SAVE lock)",
        &["check", "passive"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:check-hazard",
        "talkdnd check hazard <hazard_name> --ability <ability> --dc <N>",
        "lib.rs::dispatch Cmd::Check; audit.rs::audit; check.rs::run_hazard",
        "integrity.yaml, rolls.log, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): may create integrity.yaml and a baseline, and logs the hazard saving throw; takes SAVE before those writes, then the integrity lock; fails closed and writes nothing when the lock is unavailable",
        &["check", "hazard", "extreme-cold", "--ability", "con", "--dc", "10"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:integrity-status",
        "talkdnd integrity status",
        "lib.rs::dispatch Cmd::Integrity; lib.rs::print_audit; audit.rs::audit",
        "integrity.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): may create the manifest and baseline (not read-only); takes SAVE before the integrity lock; fails closed and writes nothing when the lock is unavailable",
        &["integrity", "status"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:integrity-accept",
        "talkdnd integrity accept --reason",
        "lib.rs::dispatch Cmd::Integrity; audit.rs::accept",
        "integrity.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): rewrites the manifest baseline and logs the reason; takes SAVE before the integrity lock; fails closed and writes nothing when the lock is unavailable",
        &["integrity", "accept", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:checkpoint-text",
        "talkdnd checkpoint <text>",
        "lib.rs::dispatch Cmd::Checkpoint; checkpoint.rs::append",
        "Sessions/*.md, integrity.yaml",
        UnadoptedWrite,
        "appends a checkpoint section to the newest session log",
        &["checkpoint", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:checkpoint-snapshot",
        "talkdnd checkpoint snapshot",
        "lib.rs::dispatch Cmd::Checkpoint; checkpoint.rs::snapshot",
        "checkpoints/<id>/, integrity.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing; then checkpoint .talkdnd.lock, then integrity; fails closed when the lock is unavailable",
        &["checkpoint", "snapshot"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:checkpoint-restore",
        "talkdnd checkpoint restore",
        "lib.rs::dispatch Cmd::Checkpoint; checkpoint.rs::restore_inner",
        "whole save, Saves/_backups/, integrity.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing; then checkpoint .talkdnd.lock, then integrity; fails closed when the lock is unavailable",
        &["checkpoint", "restore", "probe", "--yes"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:checkpoint-read",
        "talkdnd checkpoint list|show",
        "lib.rs::dispatch Cmd::Checkpoint; checkpoint.rs::run List/Show",
        "none",
        ReadOnly,
        "reads the checkpoint directory and manifests only; whole-CLI run is tree-identical under the protocol (no SAVE lock)",
        &["checkpoint", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:snapshot-diff",
        "talkdnd snapshot diff",
        "lib.rs::dispatch Cmd::Snapshot; diff.rs::run",
        "none",
        ReadOnly,
        "compares checkpoints and the current tree without writing",
        &["snapshot", "diff", "probe", "current"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:log",
        "talkdnd log <text>",
        "lib.rs::dispatch Cmd::Log; save.rs::append",
        "Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): appends one line to the newest session log while SAVE is held; fails closed and writes nothing when the lock is unavailable; does not truncate existing lines",
        &["log", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:log-rolls",
        "talkdnd log rolls",
        "lib.rs::dispatch Cmd::Log; rolls.rs::show",
        "none",
        ReadOnly,
        "prints rolls.log without appending; whole-CLI run is tree-identical under the protocol (tracked = None, no SAVE lock)",
        &["log", "rolls"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:memory-write",
        "talkdnd memory add|remove",
        "lib.rs::dispatch Cmd::Memory; memory.rs::run; memory.rs::store",
        "memory.yaml, save-meta.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["memory", "add", "gate-probe", "fact"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:memory-list",
        "talkdnd memory list",
        "lib.rs::dispatch Cmd::Memory; memory.rs::run List",
        "none",
        ReadOnly,
        "loads memory.yaml only",
        &["memory", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:entity-write",
        "talkdnd entity add|rename|retire",
        "lib.rs::dispatch Cmd::Entity; entity.rs::run; entity.rs::store; entity.rs::log_line",
        "entities.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["entity", "add", "--type", "npc", "--name", "Probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:entity-read",
        "talkdnd entity list|show",
        "lib.rs::dispatch Cmd::Entity; entity.rs::run List/Show",
        "none",
        ReadOnly,
        "loads entities.yaml only",
        &["entity", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:relation-write",
        "talkdnd relation add|end",
        "lib.rs::dispatch Cmd::Relation; graph.rs::run; graph.rs::store",
        "relations.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["relation", "add", "--type", "knows", "--from", "a", "--to", "b"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:relation-read",
        "talkdnd relation list|show|context",
        "lib.rs::dispatch Cmd::Relation; graph.rs::run List/Show/Context",
        "none",
        ReadOnly,
        "loads relations.yaml only",
        &["relation", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:time-write",
        "talkdnd time enable|disable|set|advance|event add|done|skip|casting start|enter|leave|finish|interrupt",
        "lib.rs::dispatch Cmd::Time; worldtime.rs::run; worldtime.rs::run_casting; worldtime.rs::store",
        "world-time.yaml, combat/party-state.yaml (casting receipt), Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["time", "enable"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:time-read",
        "talkdnd time show / talkdnd time event list / talkdnd time casting status",
        "lib.rs::dispatch Cmd::Time; worldtime.rs::run Show/EventList/CastingStatus",
        "none",
        ReadOnly,
        "loads world-time.yaml and the attached encounter, when present",
        &["time", "show"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:advancement-identity-preview",
        "talkdnd advancement identity-preview",
        "lib.rs::dispatch Cmd::Advancement; advancement_identity.rs::run",
        "none",
        ReadOnly,
        "reports card identity bindings and the proposed append",
        &["advancement", "identity-preview"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:settings-dice",
        "talkdnd settings dice on|off",
        "lib.rs::dispatch Cmd::Settings; settings.rs::set_dice; migrate.rs::write_meta",
        "save-meta.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["settings", "dice", "on"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:settings-style-write",
        "talkdnd settings style set",
        "lib.rs::dispatch Cmd::Settings; memory.rs::run_style; migrate.rs::write_meta",
        "save-meta.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["settings", "style", "set", "pace", "fast", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:settings-style-read",
        "talkdnd settings style show",
        "lib.rs::dispatch Cmd::Settings; memory.rs::run_style Show",
        "none",
        ReadOnly,
        "reads memory and settings only",
        &["settings", "style", "show"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:settings-automation-write",
        "talkdnd settings automation set|reset",
        "lib.rs::dispatch Cmd::Settings; settings.rs::run_automation; migrate.rs::write_meta",
        "save-meta.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["settings", "automation", "set", "resolution", "auto", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:settings-hardness-write",
        "talkdnd settings hardness set|reset",
        "lib.rs::dispatch Cmd::Settings; settings.rs::run_hardness; migrate.rs::write_meta",
        "save-meta.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["settings", "hardness", "set", "narrative", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:settings-tone-write",
        "talkdnd settings tone set|boundary add|boundary remove",
        "lib.rs::dispatch Cmd::Settings; settings.rs::run_tone; migrate.rs::write_meta",
        "save-meta.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["settings", "tone", "set", "magic", "low", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:settings-optional-rules",
        "talkdnd settings optional-rules --flanking|--massive-damage|--morale|--spell-points",
        "lib.rs::dispatch Cmd::Settings; settings.rs::run_optional_rules; migrate.rs::write_meta",
        "save-meta.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["settings", "optional-rules", "--flanking", "on"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:settings-read",
        "talkdnd settings / talkdnd settings dice / talkdnd settings automation / talkdnd settings hardness / talkdnd settings tone / talkdnd settings optional-rules",
        "lib.rs::dispatch Cmd::Settings; settings.rs::lines; settings.rs::automation_lines; settings.rs::hardness_lines; settings.rs::tone_lines; settings.rs::optional_rules_lines",
        "none",
        ReadOnly,
        "prints settings; no subcommand and no value are read-only",
        &["settings"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:sandbox-write",
        "talkdnd sandbox init|poi add|poi status|fact add",
        "lib.rs::dispatch Cmd::Sandbox; sandbox.rs::run; sandbox.rs::store",
        "sandbox.yaml, canon.md, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["sandbox", "fact", "add", "gate-probe-fact"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:sandbox-read",
        "talkdnd sandbox show|fact list",
        "lib.rs::dispatch Cmd::Sandbox; sandbox.rs::run Show/FactList",
        "none",
        ReadOnly,
        "loads sandbox.yaml only",
        &["sandbox", "show"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:clock-write",
        "talkdnd clock add|tick|resolve",
        "lib.rs::dispatch Cmd::Clock; clocks.rs::run; clocks.rs::store",
        "clocks.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["clock", "add", "gate-probe-clock"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:clock-read",
        "talkdnd clock list|show",
        "lib.rs::dispatch Cmd::Clock; clocks.rs::run List/Show",
        "none",
        ReadOnly,
        "loads clocks.yaml only",
        &["clock", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:supplies-show",
        "talkdnd supplies show",
        "lib.rs::dispatch Cmd::Supplies; supplies.rs::run_supplies Show",
        "none",
        ReadOnly,
        "loads supplies.yaml only; whole-CLI run is tree-identical under the protocol (no SAVE lock)",
        &["supplies", "show"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:supplies-write",
        "talkdnd supplies set|use|attune|unattune",
        "lib.rs::dispatch Cmd::Supplies; supplies.rs::run_supplies; supplies.rs::store",
        "supplies.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["supplies", "set", "--rations", "5"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:downtime-list",
        "talkdnd downtime list",
        "lib.rs::dispatch Cmd::Downtime; supplies.rs::run_downtime List",
        "none",
        ReadOnly,
        "loads supplies.yaml only; whole-CLI run is tree-identical under the protocol (no SAVE lock)",
        &["downtime", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:downtime-log",
        "talkdnd downtime log <character> <activity> <target> --days <N>",
        "lib.rs::dispatch Cmd::Downtime; supplies.rs::run_downtime Log; supplies.rs::store",
        "supplies.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["downtime", "log", "Aria", "crafting", "Potion of Healing", "--days", "1", "--required", "5"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:bastion-read",
        "talkdnd bastion show|facility list",
        "lib.rs::dispatch Cmd::Bastion; bastion.rs::run Show/FacilityList",
        "none",
        ReadOnly,
        "loads bastion.yaml only; uninitialized saves remain read-only (no SAVE lock)",
        &["bastion", "show"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:bastion-write",
        "talkdnd bastion init|facility add|facility upgrade|turn",
        "lib.rs::dispatch Cmd::Bastion; bastion.rs::run; bastion.rs::store",
        "bastion.yaml, rolls.log, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["bastion", "turn", "--order", "maintain"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:treasure-roll",
        "talkdnd treasure roll --cr <CR> --kind individual|hoard [--into-loot]",
        "lib.rs::dispatch Cmd::Treasure; treasure.rs::run",
        "rolls.log, progress.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): logs treasure rolls to rolls.log and optionally deposits into progress.yaml under SAVE lock; fails closed when lock is unavailable",
        &["treasure", "roll", "--cr", "0-4", "--kind", "individual"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:chase-read",
        "talkdnd chase status",
        "lib.rs::dispatch Cmd::Chase; chase.rs::run Status",
        "none",
        ReadOnly,
        "loads chase.yaml only; uninitialized saves remain read-only (no SAVE lock)",
        &["chase", "status"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:chase-write",
        "talkdnd chase start|dash|step|end",
        "lib.rs::dispatch Cmd::Chase; chase.rs::run; chase.rs::store",
        "chase.yaml, rolls.log, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing chase.yaml and logs; fails closed and writes nothing when the lock is unavailable",
        &["chase", "end"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:challenge-read",
        "talkdnd challenge status",
        "lib.rs::dispatch Cmd::Challenge; challenge.rs::run Status",
        "none",
        ReadOnly,
        "loads challenges.yaml only; uninitialized saves remain read-only (no SAVE lock)",
        &["challenge", "status"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:challenge-write",
        "talkdnd challenge start|check|tick|end",
        "lib.rs::dispatch Cmd::Challenge; challenge.rs::run; challenge.rs::store",
        "challenges.yaml, rolls.log, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing challenges.yaml and logs; fails closed and writes nothing when the lock is unavailable",
        &["challenge", "end", "probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:perception-brief",
        "talkdnd perception-brief",
        "lib.rs::dispatch Cmd::PerceptionBrief; director.rs::run_perception_brief",
        "none",
        ReadOnly,
        "reads character sheets and scene context only; never writes",
        &["perception-brief"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:director-brief",
        "talkdnd director brief",
        "lib.rs::dispatch Cmd::Director; director.rs::run_director",
        "none",
        ReadOnly,
        "reads quests, clocks, entities, party state, and logs for DM pacing brief only; never writes",
        &["director", "brief"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:db-rebuild",
        "talkdnd db rebuild",
        "lib.rs::dispatch Cmd::Db; savedb.rs::run Rebuild; savedb.rs::rebuild_shadow_index",
        "save.db",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before rebuilding save.db; fails closed and writes nothing when the lock is unavailable",
        &["db", "rebuild"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:db-import",
        "talkdnd db import-yaml",
        "lib.rs::dispatch Cmd::Db; savedb.rs::run ImportYaml; savedb.rs::import_yaml_ledgers",
        "save.db",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before importing YAML ledgers into save.db; fails closed and writes nothing when the lock is unavailable",
        &["db", "import-yaml"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:db-export",
        "talkdnd db export-yaml",
        "lib.rs::dispatch Cmd::Db; savedb.rs::run ExportYaml; savedb.rs::export_yaml_ledgers",
        "entities.yaml, relations.yaml, reveals.yaml, memory.yaml, sandbox.yaml, clocks.yaml, original.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before exporting YAML ledgers back into the save slot (or reads cleanly when --out <dir> is specified); fails closed and writes nothing when the lock is unavailable",
        &["db", "export-yaml"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:db-read",
        "talkdnd db status|search|query|export-yaml --out",
        "lib.rs::dispatch Cmd::Db; savedb.rs::run Status/Search/Query/ExportYaml",
        "none",
        ReadOnly,
        "inspects save.db status, queries structured tables or FTS5 shadow index, or exports to --out (search/query auto-import under SAVE lock only when missing or stale)",
        &["db", "status"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:secret-write",
        "talkdnd secret add|remove",
        "lib.rs::dispatch Cmd::Secret; secret.rs::add/remove; secret.rs::store_manual; secret.rs::invalidate",
        "secret-terms.yaml, secret-terms.cache.json",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["secret", "add", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:secret-import-apply",
        "talkdnd secret import --apply",
        "lib.rs::dispatch Cmd::Secret; secret.rs::import_lines",
        "secret-terms.yaml, secret-terms.cache.json",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["secret", "import", "--from", "{save}/gate-probe-terms.txt", "--apply"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:secret-import-dry-run",
        "talkdnd secret import (default dry-run)",
        "lib.rs::dispatch Cmd::Secret; secret.rs::import_lines (!apply)",
        "none",
        ReadOnly,
        "previews the import without writing the term list or the cache",
        &["secret", "import", "--from", "{save}/gate-probe-terms.txt"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:secret-scan",
        "talkdnd secret scan",
        "lib.rs::dispatch Cmd::Secret; secret.rs::scan_lines",
        "none",
        ReadOnly,
        "reads one file and reports counts and line numbers",
        &["secret", "scan"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:secret-list",
        "talkdnd secret list",
        "lib.rs::dispatch Cmd::Secret; secret.rs::list_lines; secret.rs::collect; secret.rs::store_cache",
        "secret-terms.cache.json",
        ControlMetadata,
        "control metadata: the cache is written atomically, stays out of the user backup and takes no SAVE lock",
        &["secret", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:guard",
        "talkdnd guard <text>",
        "lib.rs::dispatch Cmd::Guard; secret.rs::guard_terms; secret.rs::store_cache",
        "secret-terms.cache.json",
        ControlMetadata,
        "control metadata: the cache is written atomically, stays out of the user backup and takes no SAVE lock",
        &["guard", "gate-probe", "text"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:identify",
        "talkdnd identify / talkdnd identify --appearance",
        "lib.rs::dispatch Cmd::Identify; identify.rs::identify; identify.rs::set_appearance",
        "identified.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["identify", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:reveal-add",
        "talkdnd reveal add",
        "lib.rs::dispatch Cmd::Reveal; reveal.rs::add; reveal.rs::add_original",
        "reveals.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["reveal", "add", "gate-probe", "fact"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:reveal-read",
        "talkdnd reveal list|check",
        "lib.rs::dispatch Cmd::Reveal; reveal.rs::list/check",
        "none",
        ReadOnly,
        "loads reveals.yaml only",
        &["reveal", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:original-add",
        "talkdnd original add",
        "lib.rs::dispatch Cmd::Original; original.rs::add; original.rs::store",
        "original.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["original", "add", "--type", "npc", "--name", "Probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:original-plan",
        "talkdnd original plan",
        "lib.rs::dispatch Cmd::Original; original.rs::plan",
        "dm-plan.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["original", "plan"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:original-mode",
        "talkdnd original branch|premise add|detach",
        "lib.rs::dispatch Cmd::Original; original.rs::branch/add_premise/detach; migrate.rs::write_meta",
        "save-meta.yaml, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["original", "branch", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:original-read",
        "talkdnd original list|status",
        "lib.rs::dispatch Cmd::Original; original.rs::list/status_lines",
        "none",
        ReadOnly,
        "loads original.yaml only",
        &["original", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:handout-show",
        "talkdnd handout show",
        "lib.rs::dispatch Cmd::Handout; handout.rs::show",
        "handouts/<id>.<ext>, handouts.yaml, reveals.yaml, Sessions/*.md, book-dir handouts.yaml (built when missing)",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["handout", "show", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:handout-build",
        "talkdnd handout build",
        "lib.rs::dispatch Cmd::Handout; handout.rs::rebuild",
        "book-dir handouts.yaml",
        UnadoptedWrite,
        "rewrites the handout registry; a book folder may live inside the save, so it is treated as a writer",
        &["handout", "build"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:handout-mark",
        "talkdnd handout mark",
        "lib.rs::dispatch Cmd::Handout; handout.rs::mark",
        "book-dir handouts.yaml",
        UnadoptedWrite,
        "rewrites the handout registry; a book folder may live inside the save, so it is treated as a writer",
        &["handout", "mark", "gate-probe", "--player"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:handout-list",
        "talkdnd handout list (player view)",
        "lib.rs::dispatch Cmd::Handout; handout.rs::list (!dm)",
        "none",
        ReadOnly,
        "the player view reads the save's shown list and never touches a book registry",
        &["handout", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:handout-list-dm",
        "talkdnd handout list --dm",
        "lib.rs::dispatch Cmd::Handout; handout.rs::list; handout.rs::registries; handout.rs::build; handout.rs::store",
        "book-dir handouts.yaml",
        UnadoptedWrite,
        "--dm lists the whole registry and builds/writes handouts.yaml when it is missing",
        &["handout", "list", "--dm"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:adventure-section-write",
        "talkdnd adventure section ... --reason",
        "lib.rs::dispatch Cmd::Adventure; adventure.rs::section",
        "Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["adventure", "section", "gate-probe", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:adventure-section-read",
        "talkdnd adventure section (no --reason) / --list",
        "lib.rs::dispatch Cmd::Adventure; adventure.rs::section",
        "none",
        ReadOnly,
        "a normal read writes no log; --list prints headings and returns before the log write, even with --reason",
        &["adventure", "section", "--list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:adventure-search",
        "talkdnd adventure search",
        "lib.rs::dispatch Cmd::Adventure; adventure.rs::search",
        "none",
        ReadOnly,
        "searches the page edition without writing",
        &["adventure", "search", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:adventure-index-build",
        "talkdnd adventure index build",
        "lib.rs::dispatch Cmd::Adventure; bookindex.rs::run Build; bookindex.rs::build_one",
        "book-dir structured.json (may be inside the save)",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before writing targets; fails closed and writes nothing when the lock is unavailable",
        &["adventure", "index", "build"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:adventure-index-read",
        "talkdnd adventure index show|search|assets|describe (no --reason)",
        "lib.rs::dispatch Cmd::Adventure; bookindex.rs::run Show/Search/Assets/Describe",
        "none",
        ReadOnly,
        "reads structured.json or verified visual metadata only",
        &["adventure", "index", "show", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:adventure-index-describe-write",
        "talkdnd adventure index describe ... --dm --reason",
        "lib.rs::dispatch Cmd::Adventure; bookindex.rs::run Describe",
        "Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): takes the SAVE lock before appending DM visual audit line to session log; fails closed when the lock is unavailable",
        &["adventure", "index", "describe", "gate-probe", "p0001-00", "--dm", "--reason", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:known",
        "talkdnd known",
        "lib.rs::dispatch Cmd::Known; known.rs::lines",
        "none",
        ReadOnly,
        "player view assembled from reads only",
        &["known"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:knowledge",
        "talkdnd knowledge search|get|cite|context|related",
        "lib.rs::dispatch Cmd::Knowledge; knowledge.rs::run",
        "none",
        ReadOnly,
        "read-only knowledge API",
        &["knowledge", "search", "gate-probe"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:oracle",
        "talkdnd oracle",
        "lib.rs::dispatch Cmd::Oracle; oracle.rs::run",
        "none",
        ReadOnly,
        "reads and prints; never touches the save",
        &["oracle", "yes-no"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:options",
        "talkdnd options",
        "lib.rs::dispatch Cmd::Options; lib.rs::print_options",
        "none",
        ReadOnly,
        "prints ruleset options",
        &["options"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:data-status",
        "talkdnd data status",
        "lib.rs::data_cmd DataCmd::Status",
        "none",
        ReadOnly,
        "reads local data files only",
        &["data", "status"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:data-import",
        "talkdnd data import",
        "lib.rs::data_cmd DataCmd::Import; classdata.rs::run_import",
        "Rules/chargen/local/imported-<ruleset>.yaml (outside the save)",
        ReadOnly,
        "writes a rules data file outside the save, never save content",
        &["data", "import"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:asset",
        "talkdnd asset list|install|verify|uninstall",
        "lib.rs::dispatch Cmd::Asset; asset.rs",
        "bundled assets outside the save (.talkdnd/assets/, Rules/, Adventures/)",
        ReadOnly,
        "manages bundled assets outside the save, never modifies Saves/",
        &["asset", "list"]
    ),
    writer!(
        Talkdnd,
        "talkdnd:library",
        "talkdnd library tidy|merge|scan|packs|choose",
        "lib.rs::dispatch Cmd::Library; library.rs",
        "book library outside the save (.talkdnd/books.yaml, Adventures/, Rules/)",
        ReadOnly,
        "writes the book library outside the save, never save content",
        &["library", "packs"]
    ),
    // ------------------------------------------------------ combat-sim ----
    writer!(
        CombatSim,
        "combat-sim:state-write",
        "combat-sim init|attack|grapple|shove|damage|heal|save|check|cast|use|condition add|remove|move|ready|trigger|ready-clear|fly|fall|interact|deathsave|next|rest|activate|add",
        "cli.rs::run_cli; cli.rs::run_state_command",
        "combat/*.state.json, combat/party-state.yaml, rolls.log, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock): state.save, party.save and log append run while the SAVE lock is held; a failed step reports which stage was written",
        &["init"]
    ),
    writer!(
        CombatSim,
        "combat-sim:new",
        "combat-sim new",
        "cli.rs::run_cli Command::New; cli.rs::new_state",
        "combat/*.state.json, combat/party-state.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): creates or overwrites a state file (and associates party when the path is in the manifest state_dir) after taking the SAVE lock",
        &["new", "--encounter", "gate-probe"]
    ),
    writer!(
        CombatSim,
        "combat-sim:quick",
        "combat-sim quick",
        "cli.rs::run_cli Command::Quick; cli.rs::quick_state",
        "combat/*.state.json, combat/party-state.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): creates the ad-hoc encounter state after taking the SAVE lock",
        &["quick", "--foe", "gate-probe"]
    ),
    writer!(
        CombatSim,
        "combat-sim:roll",
        "combat-sim roll",
        "cli.rs::run_cli Command::Roll; player.rs::append_roll",
        "combat/*.state.json, combat/party-state.yaml, rolls.log, Sessions/*.md",
        AdoptedWrite,
        "adopted (SAVE lock) by actual write targets: without --state only appends rolls.log; with --state pointing at an existing file also saves state/party and the session log",
        &["roll", "1d20"]
    ),
    writer!(
        CombatSim,
        "combat-sim:party-write",
        "combat-sim party rest|set-hp|sync",
        "cli.rs::run_party",
        "combat/party-state.yaml",
        AdoptedWrite,
        "adopted (SAVE lock): rewrites party-state.yaml after taking the SAVE lock",
        &["party", "set-hp", "gate-probe", "1"]
    ),
    writer!(
        CombatSim,
        "combat-sim:party-show",
        "combat-sim party show",
        "cli.rs::run_party PartyCommand::Show",
        "none",
        ReadOnly,
        "prints party state and returns before party.save",
        &["party", "show"]
    ),
    writer!(
        CombatSim,
        "combat-sim:content-import-srd",
        "combat-sim content import-srd",
        "cli.rs::run_content ContentCommand::ImportSrd",
        "--out content files (inside the save when --out points there)",
        AdoptedWrite,
        "adopted (SAVE lock) when --out is inside a protocol-enabled save; out-of-save --out is allowed; no dry-run exists",
        &["content", "import-srd", "--out", "{save}/content"]
    ),
    writer!(
        CombatSim,
        "combat-sim:content-import-srd-prose",
        "combat-sim content import-srd-prose",
        "cli.rs::run_content ContentCommand::ImportSrdProse; srd_prose::import",
        "--out content files (inside the save when --out points there)",
        AdoptedWrite,
        "adopted (SAVE lock) when --out is inside a protocol-enabled save; out-of-save --out is allowed; no dry-run exists",
        &["content", "import-srd-prose", "--edition", "2024", "--index", "gate-probe", "--out", "{save}/content"]
    ),
    writer!(
        CombatSim,
        "combat-sim:content-import-srd-pack",
        "combat-sim content import-srd-pack",
        "cli.rs::run_content ContentCommand::ImportSrdPack; srd_pack::import",
        "--out content files (inside the save when --out points there)",
        AdoptedWrite,
        "adopted (SAVE lock) when --out is inside a protocol-enabled save; out-of-save --out is allowed; no dry-run exists",
        &["content", "import-srd-pack", "--edition", "2024", "--src", "gate-probe", "--out", "{save}/content"]
    ),
    writer!(
        CombatSim,
        "combat-sim:pack-build",
        "combat-sim content pack build (without --dry-run)",
        "cli.rs::run_content PackCommand::Build; content::full_pack::build",
        "--out pack file (inside the save when --out points there)",
        AdoptedWrite,
        "adopted (SAVE lock) when --out is inside a protocol-enabled save; out-of-save --out is allowed; only --dry-run is read-only",
        &["content", "pack", "build", "--edition", "2024", "--book", "phb", "--index", "gate-probe", "--out", "{save}/content"]
    ),
    writer!(
        CombatSim,
        "combat-sim:pack-release",
        "combat-sim content pack release (without --dry-run)",
        "cli.rs::run_content PackCommand::Release; content::full_pack::release",
        "--out release bundle (inside the save when --out points there)",
        AdoptedWrite,
        "adopted (SAVE lock) when --out is inside a protocol-enabled save; out-of-save --out is allowed; only --dry-run is read-only",
        &["content", "pack", "release", "--packs", "gate-probe", "--out", "{save}/content"]
    ),
    writer!(
        CombatSim,
        "combat-sim:pack-build-dry-run",
        "combat-sim content pack build --dry-run",
        "cli.rs::run_content PackCommand::Build (dry_run)",
        "none",
        ReadOnly,
        "--dry-run validates and reports without writing any pack file",
        &["content", "pack", "build", "--edition", "2024", "--book", "phb", "--index", "gate-probe", "--out", "{save}/content", "--dry-run"]
    ),
    writer!(
        CombatSim,
        "combat-sim:pack-release-dry-run",
        "combat-sim content pack release --dry-run",
        "cli.rs::run_content PackCommand::Release (dry_run)",
        "none",
        ReadOnly,
        "--dry-run prints the manifest and writes nothing",
        &["content", "pack", "release", "--packs", "gate-probe", "--out", "{save}/content", "--dry-run"]
    ),
    writer!(
        CombatSim,
        "combat-sim:content-read",
        "combat-sim content list|show|check",
        "cli.rs::run_content List/Show/Check",
        "none",
        ReadOnly,
        "reads content sources only",
        &["content", "list"]
    ),
    writer!(
        CombatSim,
        "combat-sim:pack-read",
        "combat-sim content pack list|show|verify",
        "cli.rs::run_content PackCommand::List/Show/Verify",
        "none",
        ReadOnly,
        "reads loaded packs only",
        &["content", "pack", "list"]
    ),
    writer!(
        CombatSim,
        "combat-sim:status",
        "combat-sim status",
        "cli.rs::run_cli Command::Status; cli.rs::print_status",
        "none",
        ReadOnly,
        "prints the state file; --player only reads identified.yaml",
        &["status"]
    ),
    writer!(
        CombatSim,
        "combat-sim:scene",
        "combat-sim scene",
        "cli.rs::run_cli Command::Scene; cli.rs::print_scene",
        "none",
        ReadOnly,
        "prints the scene from the state file",
        &["scene"]
    ),
    writer!(
        CombatSim,
        "combat-sim:log",
        "combat-sim log",
        "cli.rs::run_cli Command::Log; cli.rs::print_log",
        "none",
        ReadOnly,
        "prints the state log",
        &["log"]
    ),
    writer!(
        CombatSim,
        "combat-sim:simulate",
        "combat-sim simulate",
        "cli.rs::run_cli Command::Simulate; cli.rs::run_simulate",
        "none",
        ReadOnly,
        "runs encounters in memory and writes no state",
        &["simulate", "--encounter", "gate-probe", "--runs", "1"]
    ),
];

/// Look one registry entry up by id.
pub fn writer(entry: &str) -> Option<&'static Writer> {
    WRITERS.iter().find(|w| w.entry == entry)
}

/// The gate class of one registry entry.
///
/// Panics on an unknown id: ids come from the exhaustive `match` in each CLI,
/// so an unknown id is a programming error, not a runtime condition.
pub fn class_of(entry: &str) -> Class {
    writer(entry)
        .unwrap_or_else(|| panic!("transition gate: unknown writer entry `{entry}`"))
        .class
}
