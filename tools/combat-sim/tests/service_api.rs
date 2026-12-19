//! In-process service-layer regression (Issue #371, AC-4).
//!
//! These tests never spawn the CLI. They build the same synthetic engine
//! fixture the CLI tests use, save it to a scratch folder, and drive a whole
//! encounter through `combat_sim::service`:
//!
//! - a hit that opens a Shield-like reaction (`warding`),
//! - `status` projection (text, JSON, player mask),
//! - explicit `reaction take` / `pass` with the original hit roll replay,
//! - at-most-once damage and resource settlement,
//! - structured errors for illegal commands, duplicate confirmations,
//!   missing content packs and unseen targets.
//!
//! No stdout/stderr side effects exist in the service layer, so anything these
//! tests observe is the returned `Response` value.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::ContentSources;
use combat_sim::dice::DiceRng;
use combat_sim::service::{
    self, AttackRequest, CastRequest, Context, ReactionRequest, RollRequest, StatusRequest,
};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::Value;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "combat-sim-service-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.join(name);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create fixture parent");
        }
        fs::write(&path, text).expect("write fixture");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn fixture(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/engine")
        .join(relative)
}

fn sources() -> ContentSources {
    ContentSources {
        campaign: Some(fixture("manifest.yaml")),
        ..ContentSources::default()
    }
}

/// Build, save and return one `test-fight` encounter with the given party.
fn encounter(scratch: &Scratch, label: &str, party: &[&str]) -> PathBuf {
    let registry = sources().load().expect("synthetic content loads");
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "test-fight".to_string(),
            party: party.iter().map(|id| id.to_string()).collect(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("synthetic encounter builds");
    let brute = state.find_index("Brute A").expect("Brute A");
    let warden = state.find_index("Warden B").expect("Warden B");
    state.round = 1;
    state.initiative = vec![brute, warden];
    state.turn = 0;
    let path = scratch.dir.join(format!("{label}.state.json"));
    state.save(&path).expect("save synthetic state");
    path
}

fn context(path: &Path) -> Context {
    Context {
        sources: sources(),
        state: Some(path.to_path_buf()),
        save: None,
        seed: None,
        player: false,
    }
}

fn find_hit_seed() -> u64 {
    (1..5000u64)
        .find(|seed| (11..=15).contains(&combat_sim::dice::seeded_rng(*seed).roll_die(20)))
        .expect("a seed whose first d20 lands in the warding window")
}

fn attack_request() -> AttackRequest {
    AttackRequest {
        attacker: "Brute A".to_string(),
        target: "Warden B".to_string(),
        attack: Some("club".to_string()),
        adv: false,
        dis: false,
        multi: false,
        no_reactions: false,
        nonlethal: false,
        unarmed: false,
        offhand: false,
        adjacent: false,
        one: false,
        force: false,
        use_bi: false,
        use_inspiration: false,
    }
}

fn status_json(ctx: &Context) -> Value {
    let response = service::status(
        ctx,
        StatusRequest {
            json: true,
            hide_dc: false,
        },
    )
    .expect("status projection");
    response.json.expect("json mode returns a value")
}

fn ward(ctx: &Context) -> i32 {
    let state = EncounterState::load(ctx.state_path()).expect("load state");
    let index = state.find_index("Warden B").expect("Warden B");
    state.combatants[index]
        .resources
        .get("ward")
        .map(|resource| resource.current)
        .expect("ward resource")
}

fn hp(ctx: &Context) -> i32 {
    let state = EncounterState::load(ctx.state_path()).expect("load state");
    let index = state.find_index("Warden B").expect("Warden B");
    state.combatants[index].hp
}

#[test]
fn request_json_matches_the_cli_reaction_protocol() {
    let request = attack_request();
    let cli = combat_sim::cli::Command::Attack {
        attacker: request.attacker.clone(),
        target: request.target.clone(),
        attack: request.attack.clone(),
        adv: request.adv,
        dis: request.dis,
        multi: request.multi,
        no_reactions: request.no_reactions,
        nonlethal: request.nonlethal,
        unarmed: request.unarmed,
        offhand: request.offhand,
        adjacent: request.adjacent,
        one: request.one,
        force: request.force,
        use_bi: request.use_bi,
        use_inspiration: request.use_inspiration,
    };
    assert_eq!(
        request.to_command_json(),
        serde_json::to_value(&cli).expect("serialize CLI command"),
        "a service Attack must store the same pending command as the CLI"
    );

    let cast = CastRequest {
        who: "Caster C".to_string(),
        ability: "focus-spell".to_string(),
        targets: vec!["Brute A".to_string()],
        option: None,
        slot: Some(1),
        material: None,
        ignore_components: false,
        confirm_manual: Some(true),
        adv: false,
        dis: false,
        no_reactions: false,
        nonlethal: false,
        force: false,
        exempt: Vec::new(),
        unanchored: false,
        ring: false,
        side: None,
        facing: None,
        no_legendary_resist: false,
        use_legendary_resist: false,
        sustain: false,
        amount: None,
        metamagic: None,
        scroll: false,
    };
    let cli = combat_sim::cli::Command::Cast {
        who: cast.who.clone(),
        ability: cast.ability.clone(),
        targets: cast.targets.clone(),
        option: cast.option,
        slot: cast.slot,
        material: cast.material.clone(),
        ignore_components: cast.ignore_components,
        confirm_manual: cast.confirm_manual,
        adv: cast.adv,
        dis: cast.dis,
        no_reactions: cast.no_reactions,
        nonlethal: cast.nonlethal,
        force: cast.force,
        exempt: cast.exempt.clone(),
        unanchored: cast.unanchored,
        ring: cast.ring,
        side: None,
        facing: None,
        no_legendary_resist: cast.no_legendary_resist,
        use_legendary_resist: cast.use_legendary_resist,
        sustain: cast.sustain,
        amount: cast.amount,
        metamagic: None,
        scroll: cast.scroll,
    };
    assert_eq!(
        cast.to_command_json(),
        serde_json::to_value(&cli).expect("serialize CLI command"),
        "a service Cast must store the same pending command as the CLI"
    );
}

/// Pending files written before `--exempt` existed must keep loading: the new
/// `CastRequest` field is `#[serde(default)]`.
#[test]
fn old_pending_cast_json_without_exempt_still_parses() {
    let json = serde_json::json!({
        "who": "Caster C",
        "ability": "focus-spell",
        "targets": ["Brute A"],
        "option": null,
        "slot": 1,
        "material": null,
        "ignore_components": false,
        "confirm_manual": null,
        "adv": false,
        "dis": false,
        "no_reactions": false,
        "nonlethal": false,
        "force": false
    });
    let request: CastRequest =
        serde_json::from_value(json).expect("old pending cast JSON without `exempt` must parse");
    assert!(request.exempt.is_empty());
    assert!(!request.unanchored);
    assert!(!request.sustain);
}

/// Pending attack files written before `--adjacent` existed must keep loading:
/// the new `AttackRequest` field is `#[serde(default)]`.
#[test]
fn old_pending_attack_json_without_adjacent_still_parses() {
    let json = serde_json::json!({
        "attacker": "Brute A",
        "target": "Warden B",
        "attack": "club",
        "adv": false,
        "dis": false,
        "multi": false,
        "no_reactions": false,
        "nonlethal": false,
        "unarmed": false,
        "offhand": false,
        "one": false,
        "force": false
    });
    let request: AttackRequest = serde_json::from_value(json)
        .expect("old pending attack JSON without `adjacent` must parse");
    assert!(!request.adjacent);
}

#[test]
fn shield_like_reaction_pauses_and_resumes_with_the_original_die() {
    let scratch = Scratch::new("reaction");
    let path = encounter(&scratch, "reaction", &["striker-a", "warden-b"]);
    let seed = find_hit_seed();
    let mut ctx = context(&path);
    ctx.seed = Some(seed);

    let opened = service::attack(&ctx, attack_request()).expect("attack opens a reaction");
    assert!(opened.waiting(), "{:?}", opened);
    let prompt = opened.pending_prompt.clone().expect("prompt");
    assert!(
        prompt.contains("Warden B can use Warding Reaction"),
        "{prompt}"
    );
    let notice = opened.pending_reaction.clone().expect("notice");
    assert_eq!(notice.who, "Warden B");
    assert_eq!(notice.reaction, "Warding Reaction");
    assert!(
        !opened.lines.iter().any(|line| line.contains("HIT")),
        "the hit is not committed before the player answers: {:?}",
        opened.lines
    );
    assert_eq!(hp(&ctx), 20, "no damage before the answer");
    assert_eq!(ward(&ctx), 1, "no resource before the answer");

    let status = status_json(&ctx);
    assert_eq!(status["pending_reaction"]["id"], notice.id);
    assert_eq!(status["pending_reaction"]["who"], "Warden B");
    assert_eq!(status["pending_reaction"]["reaction"], "Warding Reaction");
    let original = combat_sim::dice::seeded_rng(seed).roll_die(20);
    let saved: Value = serde_json::from_slice(&fs::read(&path).expect("read state")).unwrap();
    assert_eq!(
        saved["pending_command"]["rolls"],
        serde_json::json!([{ "sides": 20, "value": original }])
    );

    // Nothing else may write while the reaction is pending.
    let blocked = service::attack(&ctx, attack_request()).expect_err("pending blocks attacks");
    assert_eq!(blocked.kind(), "pending_reaction", "{blocked:?}");

    // A stale id is a structured refusal and leaves the file untouched.
    let before = fs::read(&path).unwrap();
    let stale = service::reaction(
        &ctx,
        &ReactionRequest {
            id: "not-the-window".to_string(),
            take: true,
        },
    )
    .expect_err("stale id");
    assert_eq!(stale.kind(), "stale_reaction", "{stale:?}");
    assert_eq!(fs::read(&path).unwrap(), before);

    // Confirmation uses an unrelated seed: the replayed hit roll must not move.
    let mut confirming = context(&path);
    confirming.seed = Some(seed.wrapping_add(12345));
    let taken = service::reaction(
        &confirming,
        &ReactionRequest {
            id: notice.id.clone(),
            take: true,
        },
    )
    .expect("take resumes the command");
    assert!(!taken.waiting());
    let after_take = EncounterState::load(&path).expect("load state");
    assert!(
        after_take
            .log
            .iter()
            .any(|line| line.contains(&format!("1d20({original})"))),
        "the original hit roll is replayed: {:?}",
        after_take.log
    );
    // Taking +5 AC turns the already-rolled hit into a miss: the damage is
    // never settled, and the ward is spent exactly once.
    let take_hp = hp(&ctx);
    assert_eq!(take_hp, 20, "the reaction negates the hit before damage");
    assert_eq!(ward(&ctx), 0, "the reaction costs exactly one ward");
    assert!(
        after_take.combatants[after_take.find_index("Warden B").unwrap()]
            .has_condition(&after_take.content, "guarded"),
        "the reaction applied its effect"
    );

    // Confirming the same window again is a duplicate confirmation.
    let replay = service::reaction(
        &ctx,
        &ReactionRequest {
            id: notice.id.clone(),
            take: true,
        },
    )
    .expect_err("already resolved");
    assert!(
        matches!(replay.kind(), "no_pending_reaction" | "stale_reaction"),
        "{replay:?}"
    );
    assert_eq!(hp(&ctx), take_hp, "duplicate confirmation never re-settles");
    assert_eq!(ward(&ctx), 0);

    // The same seed reproduces the same damage on the pass branch.
    let pass_path = encounter(&scratch, "pass", &["striker-a", "warden-b"]);
    let mut pass_ctx = context(&pass_path);
    pass_ctx.seed = Some(seed);
    let opened = service::attack(&pass_ctx, attack_request()).expect("attack opens a reaction");
    let id = opened.pending_reaction.expect("notice").id;
    service::reaction(
        &pass_ctx,
        &ReactionRequest {
            id: id.clone(),
            take: false,
        },
    )
    .expect("pass resumes the command");
    let pass_hp = hp(&pass_ctx);
    assert!(
        (11..=19).contains(&pass_hp),
        "pass settles the hit once: {pass_hp}"
    );
    assert_eq!(ward(&pass_ctx), 1, "pass keeps the reaction resource");
    let state = EncounterState::load(&pass_path).expect("load state");
    let attacks = state
        .log
        .iter()
        .filter(|line| line.contains("attacks"))
        .count();
    let damage = state
        .log
        .iter()
        .filter(|line| line.contains("takes") && line.contains("damage"))
        .count();
    assert_eq!(
        attacks, 1,
        "one attack resolution, never a retry: {:?}",
        state.log
    );
    assert_eq!(damage, 1, "one damage settlement: {:?}", state.log);
    let replay = service::reaction(&pass_ctx, &ReactionRequest { id, take: false })
        .expect_err("duplicate pass");
    assert!(
        matches!(replay.kind(), "no_pending_reaction" | "stale_reaction"),
        "{replay:?}"
    );
    assert_eq!(hp(&pass_ctx), pass_hp, "duplicate pass changes nothing");
    let state = EncounterState::load(&pass_path).expect("load state");
    assert!(!state.combatants[state.find_index("Warden B").unwrap()]
        .has_condition(&state.content, "guarded"));
}

#[test]
fn cast_goes_through_the_service_layer() {
    let scratch = Scratch::new("cast");
    let registry = sources().load().expect("content loads");
    let mut state = EncounterState::from_encounter(
        registry,
        &NewEncounter {
            encounter: "test-fight".to_string(),
            party: vec!["caster-c".to_string()],
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("encounter builds");
    let caster = state.find_index("Caster C").expect("Caster C");
    let brute = state.find_index("Brute A").expect("Brute A");
    state.round = 1;
    state.initiative = vec![caster, brute];
    state.turn = 0;
    let path = scratch.dir.join("cast.state.json");
    state.save(&path).expect("save");
    let mut ctx = context(&path);
    ctx.seed = Some(7);

    let response = service::cast(
        &ctx,
        CastRequest {
            who: "Caster C".to_string(),
            ability: "focus-spell".to_string(),
            targets: vec!["Brute A".to_string()],
            option: None,
            slot: Some(1),
            material: None,
            ignore_components: false,
            confirm_manual: None,
            adv: false,
            dis: false,
            no_reactions: false,
            nonlethal: false,
            force: false,
            exempt: Vec::new(),
            unanchored: false,
            ring: false,
            side: None,
            facing: None,
            no_legendary_resist: false,
            use_legendary_resist: false,
            sustain: false,
            amount: None,
            metamagic: None,
            scroll: false,
        },
    )
    .expect("cast resolves");
    assert!(!response.lines.is_empty());
    let state = EncounterState::load(&path).expect("load");
    let caster = state.find_index("Caster C").unwrap();
    assert_eq!(state.combatants[caster].resources["slot"].current, 1);
    assert!(state.concentration.contains_key("Caster C"));

    // The serialized response lists only the documented fields.
    let value = serde_json::to_value(&response).expect("serialize response");
    let keys: Vec<&str> = value
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    for key in &keys {
        assert!(
            matches!(*key, "lines" | "pending_prompt" | "pending_reaction"),
            "unexpected response field {key}"
        );
    }
}

#[test]
fn player_projection_and_response_fields_are_explicit() {
    let scratch = Scratch::new("player");
    let path = encounter(&scratch, "player", &["striker-a", "warden-b"]);
    let mut ctx = context(&path);
    ctx.player = true;

    let status = status_json(&ctx);
    let top: Vec<&str> = status
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let allowed_top = [
        "round",
        "turn",
        "active",
        "outcome",
        "combatants",
        "pending_reaction",
        "zones",
    ];
    for key in &top {
        assert!(allowed_top.contains(key), "unexpected status field {key}");
    }
    for required in ["round", "turn", "active", "outcome", "combatants"] {
        assert!(top.contains(&required), "missing status field {required}");
    }
    let allowed_combatant = [
        "name",
        "side",
        "kind",
        "initiative",
        "current",
        "hp",
        "max_hp",
        "effective_max_hp",
        "bloodied",
        "temp_hp",
        "ac",
        "zone",
        "pos",
        "conditions",
        "resources",
        "death_saves",
        "dormant",
        "concentrating",
        "dead",
        "knocked_out",
        "speed_left",
        "ready",
        "senses",
        "vision",
    ];
    for combatant in status["combatants"].as_array().unwrap() {
        for key in combatant.as_object().unwrap().keys() {
            assert!(
                allowed_combatant.contains(&key.as_str()),
                "unexpected combatant field {key}"
            );
        }
    }
    // The player mask must not leak the unseen enemy name.
    assert!(
        !serde_json::to_string(&status)
            .unwrap()
            .contains("\"Brute A\""),
        "player projection leaked the enemy name"
    );

    let text = service::status(
        &ctx,
        StatusRequest {
            json: false,
            hide_dc: false,
        },
    )
    .expect("text status");
    assert!(
        !text.lines.join("\n").contains("Brute A"),
        "player text status leaked the enemy name"
    );
}

#[test]
fn illegal_commands_and_missing_packs_are_structured() {
    // Illegal dice expression.
    let ctx = Context::new(sources());
    let error = service::roll(
        &ctx,
        &RollRequest {
            expression: "not-a-dice".to_string(),
            adv: false,
            dis: false,
            dc: None,
            crit: false,
        },
    )
    .expect_err("invalid expression");
    assert_eq!(error.kind(), "invalid_request", "{error:?}");

    // Unseen / unknown target is a typed not-found, not a panic or exit.
    let scratch = Scratch::new("negative");
    let path = encounter(&scratch, "negative", &["striker-a", "warden-b"]);
    let ctx = context(&path);
    let mut request = attack_request();
    request.target = "Nobody".to_string();
    let error = service::attack(&ctx, request).expect_err("unknown target");
    assert_eq!(error.kind(), "not_found", "{error:?}");

    // A campaign whose library folder is gone reports a missing content pack.
    let broken = Scratch::new("missing-pack");
    let manifest = broken.write("manifest.yaml", "name: Broken\nlibrary: [absent-library]\n");
    let ctx = Context::new(ContentSources {
        campaign: Some(manifest),
        ..ContentSources::default()
    });
    let error = ctx
        .load_content()
        .expect_err("missing library fails closed");
    assert_eq!(error.kind(), "missing_content", "{error:?}");
    assert!(
        error.message().contains("failed to load content"),
        "{error}"
    );
}

/// Same synthetic encounter, two callers: the in-process service and the real
/// binary. The rendered text, pending prompt and final settlement must agree.
#[test]
fn library_and_cli_agree_on_the_same_synthetic_encounter() {
    use std::process::Command;

    let scratch = Scratch::new("parity");
    let service_path = encounter(&scratch, "service", &["striker-a", "warden-b"]);
    let cli_path = encounter(&scratch, "cli", &["striker-a", "warden-b"]);
    let seed = find_hit_seed();

    // Roll: same expression, same seed, same rendered text.
    let mut ctx = context(&service_path);
    ctx.seed = Some(seed);
    let service_roll = service::roll(
        &ctx,
        &RollRequest {
            expression: "1d20+3".to_string(),
            adv: false,
            dis: false,
            dc: Some(15),
            crit: false,
        },
    )
    .expect("service roll");
    let cli_roll = Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg("--state")
        .arg(&cli_path)
        .args(["roll", "1d20+3", "--dc", "15", "--seed", &seed.to_string()])
        .output()
        .expect("run CLI roll");
    assert!(cli_roll.status.success());
    assert_eq!(
        String::from_utf8_lossy(&cli_roll.stdout).trim(),
        service_roll.lines.join("\n").trim(),
        "roll text must match"
    );
    assert!(
        service_roll.outcome.is_some(),
        "roll returns structured data"
    );

    // Status text projection.
    let service_status = service::status(
        &ctx,
        StatusRequest {
            json: false,
            hide_dc: false,
        },
    )
    .expect("service status");
    let cli_status = Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg("--state")
        .arg(&cli_path)
        .arg("status")
        .output()
        .expect("run CLI status");
    assert!(cli_status.status.success());
    assert_eq!(
        String::from_utf8_lossy(&cli_status.stdout).trim(),
        service_status.lines.join("\n").trim(),
        "status text must match"
    );

    // Attack: both pause before committing, with the same prompt shape.
    let opened = service::attack(&ctx, attack_request()).expect("service attack");
    let cli_attack = Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg("--state")
        .arg(&cli_path)
        .args([
            "attack",
            "Brute A",
            "Warden B",
            "club",
            "--seed",
            &seed.to_string(),
        ])
        .output()
        .expect("run CLI attack");
    assert!(cli_attack.status.success());
    let prompt = opened.pending_prompt.clone().expect("service prompt");
    // The reaction id carries a random nonce, so compare the stable text
    // around it instead of the id itself.
    let cli_prompt = String::from_utf8_lossy(&cli_attack.stdout)
        .trim()
        .to_string();
    let stable = |text: &str| {
        text.split("`reaction ")
            .next()
            .unwrap_or_default()
            .to_string()
    };
    assert_eq!(
        stable(&cli_prompt),
        stable(&prompt),
        "pending prompt must match"
    );
    assert!(prompt.contains(" take` or `reaction "), "{prompt}");
    assert!(cli_prompt.contains(" take` or `reaction "), "{cli_prompt}");

    // Answer both with pass, using a different seed: the original die is fixed.
    let service_notice = opened.pending_reaction.expect("service notice");
    let cli_status: Value = serde_json::from_slice(
        &Command::new(env!("CARGO_BIN_EXE_combat-sim"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .arg("--state")
            .arg(&cli_path)
            .args(["status", "--json"])
            .output()
            .expect("run CLI status --json")
            .stdout,
    )
    .expect("cli status json");
    let cli_id = cli_status["pending_reaction"]["id"]
        .as_str()
        .expect("cli pending id")
        .to_string();
    service::reaction(
        &ctx,
        &ReactionRequest {
            id: service_notice.id.clone(),
            take: false,
        },
    )
    .expect("service pass");
    let cli_answer = Command::new(env!("CARGO_BIN_EXE_combat-sim"))
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .arg("--state")
        .arg(&cli_path)
        .args(["reaction", &cli_id, "pass", "--seed", "999"])
        .output()
        .expect("run CLI reaction");
    assert!(cli_answer.status.success(), "{cli_answer:?}");

    let service_state = EncounterState::load(&service_path).expect("service state");
    let cli_state = EncounterState::load(&cli_path).expect("cli state");
    let service_warden = service_state.find_index("Warden B").unwrap();
    let cli_warden = cli_state.find_index("Warden B").unwrap();
    assert_eq!(
        service_state.combatants[service_warden].hp, cli_state.combatants[cli_warden].hp,
        "same seed settles the same damage"
    );
    assert_eq!(
        service_state
            .log
            .iter()
            .filter(|line| line.contains("takes") && line.contains("damage"))
            .count(),
        cli_state
            .log
            .iter()
            .filter(|line| line.contains("takes") && line.contains("damage"))
            .count(),
        "both paths settle damage exactly once"
    );
}

// ---------------------------------------------------------------------------
// Protected saves (advancement protocol adopted)
// ---------------------------------------------------------------------------

const SLOT: &str = "2030-01-02-01";

/// One synthetic play root whose save has adopted the advancement protocol.
struct Protected {
    root: PathBuf,
    save: PathBuf,
    campaign: PathBuf,
    state: PathBuf,
}

impl Protected {
    /// Build the save, the encounter state and the protocol files.
    fn new(label: &str, initialize: bool) -> Self {
        let scratch = Scratch::new(label);
        let root = scratch.dir.clone();
        fs::write(root.join("AGENTS.md"), "x").unwrap();
        let library = root.join("library");
        copy_tree(&fixture("library"), &library);
        let save = root.join("Saves").join(SLOT);
        let combat = save.join("combat");
        fs::create_dir_all(&combat).unwrap();
        let campaign = combat.join("campaign.yaml");
        fs::write(
            &campaign,
            format!(
                "name: Protected Fixture\nlibrary:\n  - \"{}\"\nstate_dir: \"{}\"\nparty: [striker-a, warden-b]\n",
                yaml_path(&library),
                yaml_path(&combat)
            ),
        )
        .unwrap();
        let registry = ContentSources {
            campaign: Some(campaign.clone()),
            ..ContentSources::default()
        }
        .load()
        .expect("protected fixture content loads");
        let mut state = EncounterState::from_encounter(
            registry,
            &NewEncounter {
                encounter: "test-fight".to_string(),
                party: vec!["striker-a".to_string(), "warden-b".to_string()],
                party_zone: None,
                adds: Vec::new(),
                in_lair: false,
            },
        )
        .expect("protected encounter builds");
        let brute = state.find_index("Brute A").expect("Brute A");
        let warden = state.find_index("Warden B").expect("Warden B");
        state.round = 1;
        state.initiative = vec![brute, warden];
        state.turn = 0;
        let state_path = combat.join("e.state.json");
        state.save(&state_path).expect("save protected state");
        if initialize {
            match advancement_lock::save_lock::init(
                &root,
                &save,
                &advancement_lock::save_lock::InitOptions::new(),
            ) {
                Ok(_) => {}
                Err(error)
                    if error.kind()
                        == advancement_lock::save_lock::ErrorKind::StatePublishedNotDurable => {}
                Err(error) => panic!("init protocol: {error}"),
            }
        }
        // Keep the scratch directory alive for the test duration.
        std::mem::forget(scratch);
        Self {
            root,
            save,
            campaign,
            state: state_path,
        }
    }

    fn ctx(&self, seed: Option<u64>) -> Context {
        Context {
            sources: ContentSources {
                campaign: Some(self.campaign.clone()),
                ..ContentSources::default()
            },
            state: Some(self.state.clone()),
            save: Some(self.save.clone()),
            seed,
            player: false,
        }
    }

    fn cli(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_combat-sim"))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .arg("--state")
            .arg(&self.state)
            .arg("--save")
            .arg(&self.save)
            .arg("--campaign")
            .arg(&self.campaign)
            .args(args)
            .output()
            .expect("run combat-sim")
    }

    fn snapshot(&self) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
        snapshot(&self.save)
    }
}

impl Drop for Protected {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn yaml_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap_or_else(|error| panic!("read {}: {error}", dir.display()))
            .map(|entry| entry.unwrap())
            .collect();
        entries.sort_by_key(|entry| entry.path());
        for entry in entries {
            let path = entry.path();
            let rel = path.strip_prefix(base).unwrap().to_path_buf();
            if entry.file_type().unwrap().is_dir() {
                out.insert(rel, None);
                walk(base, &path, out);
            } else {
                out.insert(rel, Some(fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// A protocol-enabled save with a missing SAVE state must refuse a library
/// write before touching any byte, and the CLI must refuse identically.
#[test]
fn protected_save_refuses_library_and_cli_and_leaves_bytes_untouched() {
    let protected = Protected::new("protected-refuse", true);
    // Simulate the conservative "state missing" preimage: protocol files are
    // present, the SAVE state is not.
    fs::remove_file(advancement_lock::save_lock::state_path(&protected.save))
        .expect("remove SAVE state");
    let before = protected.snapshot();

    let ctx = protected.ctx(Some(find_hit_seed()));
    let error = service::attack(&ctx, attack_request()).expect_err("missing SAVE state refuses");
    assert_eq!(error.kind(), "save_lock_unavailable", "{error:?}");
    assert!(error.message().contains("已启用成长协议"), "{error}");
    assert!(error.message().contains("未写入任何目标文件"), "{error}");
    assert_eq!(
        protected.snapshot(),
        before,
        "library refusal wrote nothing"
    );

    let output = protected.cli(&[
        "attack",
        "Brute A",
        "Warden B",
        "club",
        "--seed",
        &find_hit_seed().to_string(),
    ]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("已启用成长协议"), "{stderr}");
    assert!(stderr.contains("未写入任何目标文件"), "{stderr}");
    assert_eq!(protected.snapshot(), before, "CLI refusal wrote nothing");

    // A stateless roll that would append rolls.log is refused the same way.
    let roll_ctx = Context {
        sources: ContentSources {
            campaign: Some(protected.campaign.clone()),
            ..ContentSources::default()
        },
        save: Some(protected.save.clone()),
        ..Context::default()
    };
    let error = service::roll(
        &roll_ctx,
        &RollRequest {
            expression: "1d20".to_string(),
            adv: false,
            dis: false,
            dc: None,
            crit: false,
        },
    )
    .expect_err("protected save refuses the roll log append");
    assert_eq!(error.kind(), "save_lock_unavailable", "{error:?}");
    assert_eq!(protected.snapshot(), before, "refused roll wrote nothing");
}

/// With an intact SAVE state the public library write paths hold the lock
/// themselves: attack pauses, pass settles once, and no CLI preflight runs
/// twice (a double lock would block on the per-encounter lock).
#[test]
fn protected_save_library_write_holds_the_lock_and_cli_matches() {
    let library_side = Protected::new("protected-library", true);
    let cli_side = Protected::new("protected-cli", true);
    let seed = find_hit_seed();

    let opened = service::attack(&library_side.ctx(Some(seed)), attack_request())
        .expect("library attack acquires the protections");
    assert!(opened.waiting(), "{opened:?}");
    let notice = opened.pending_reaction.expect("pending notice");
    assert_eq!(notice.reaction, "Warding Reaction");

    // The stateless-with-save roll also writes blocks while the lock is held.
    let roll_ctx = Context {
        sources: ContentSources {
            campaign: Some(library_side.campaign.clone()),
            ..ContentSources::default()
        },
        save: Some(library_side.save.clone()),
        seed: Some(7),
        ..Context::default()
    };
    service::roll(
        &roll_ctx,
        &RollRequest {
            expression: "1d20+1".to_string(),
            adv: false,
            dis: false,
            dc: None,
            crit: false,
        },
    )
    .expect("protected roll appends while holding the SAVE lock");
    assert!(library_side.save.join("rolls.log").is_file());

    let taken = service::reaction(
        &library_side.ctx(Some(seed.wrapping_add(99))),
        &ReactionRequest {
            id: notice.id.clone(),
            take: false,
        },
    )
    .expect("library pass re-acquires the protections");
    assert!(!taken.waiting());
    let library_state = EncounterState::load(&library_side.state).expect("state");
    let warden = library_state.find_index("Warden B").unwrap();
    let library_hp = library_state.combatants[warden].hp;
    assert!(library_hp < 20, "pass settles one hit: {library_hp}");

    // The CLI goes through the same service path; if the CLI also locked, it
    // would block on the encounter lock instead of completing.
    let cli_attack = cli_side.cli(&[
        "attack",
        "Brute A",
        "Warden B",
        "club",
        "--seed",
        &seed.to_string(),
    ]);
    assert!(cli_attack.status.success(), "{cli_attack:?}");
    let status = cli_side.cli(&["status", "--json"]);
    assert!(status.status.success(), "{status:?}");
    let status: Value = serde_json::from_slice(&status.stdout).expect("status json");
    let id = status["pending_reaction"]["id"]
        .as_str()
        .expect("pending id")
        .to_string();
    let answered = cli_side.cli(&["reaction", &id, "pass", "--seed", "999"]);
    assert!(answered.status.success(), "{answered:?}");
    let cli_state = EncounterState::load(&cli_side.state).expect("state");
    let warden = cli_state.find_index("Warden B").unwrap();
    assert_eq!(
        cli_state.combatants[warden].hp, library_hp,
        "same seed settles the same damage through both callers"
    );
    assert_eq!(
        cli_state
            .log
            .iter()
            .filter(|line| line.contains("takes") && line.contains("damage"))
            .count(),
        1,
        "the protected CLI path settles damage exactly once"
    );
}
