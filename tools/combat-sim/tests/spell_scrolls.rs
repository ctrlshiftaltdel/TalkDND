//! Integration tests for Spell Scrolls (`combat-sim cast <who> <spell> --scroll`, Phase L3.2).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use combat_sim::content::ContentSources;
use combat_sim::service::{self, CastRequest, Context};
use combat_sim::state::{EncounterState, NewEncounter};
use serde_json::{json, Value};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new(label: &str) -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "combat-sim-scrolls-{label}-{}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        Self { dir }
    }

    fn write(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.dir.join(relative);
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

fn fixture_content() -> Value {
    json!({
        "abilities": [
            {
                "id": "scroll-bolt",
                "name": "Scroll Bolt",
                "tags": ["spell"],
                "activation": "action",
                "cost": {"resource": "spell-slot-1", "amount": 1},
                "slot_level": 1,
                "range": 60,
                "target": {"type": "creature", "side": "enemy", "count": 1},
                "effects": [{"damage": {"dice": "2d6", "type": "force"}}],
                "spell": {
                    "level": 1,
                    "school": "evocation",
                    "classes": ["arcane-class"],
                    "casting_time": {"amount": 1, "unit": "action"},
                    "components": {"verbal": true}
                }
            },
            {
                "id": "high-bolt",
                "name": "High Bolt",
                "tags": ["spell"],
                "activation": "action",
                "cost": {"resource": "spell-slot-3", "amount": 1},
                "slot_level": 3,
                "range": 60,
                "target": {"type": "creature", "side": "enemy", "count": 1},
                "effects": [{"damage": {"dice": "4d6", "type": "fire"}}],
                "spell": {
                    "level": 3,
                    "school": "evocation",
                    "classes": ["arcane-class"],
                    "casting_time": {"amount": 1, "unit": "action"},
                    "components": {"verbal": true}
                }
            },
            {
                "id": "divine-mend",
                "name": "Divine Mend",
                "tags": ["spell"],
                "activation": "action",
                "cost": {"resource": "spell-slot-1", "amount": 1},
                "slot_level": 1,
                "range": 30,
                "target": {"type": "self"},
                "effects": [{"heal": {"dice": "1d8"}}],
                "spell": {
                    "level": 1,
                    "school": "evocation",
                    "classes": ["divine-class"],
                    "casting_time": {"amount": 1, "unit": "action"},
                    "components": {"verbal": true}
                }
            }
        ],
        "scenes": [{
            "id": "arena",
            "name": "Arena",
            "mode": "zones",
            "zones": [{"id": "floor"}]
        }],
        "creatures": [
            {
                "id": "arcanist",
                "name": "Arcanist",
                "kind": "pc",
                "side": "party",
                "level": 1,
                "ac": 12,
                "hp": 20,
                "speed": {"walk": 30},
                "init_bonus": 2,
                "prof": 2,
                "tags": ["arcane-class"],
                "abilities": {"str": 10, "dex": 12, "con": 12, "int": 16, "wis": 10, "cha": 10},
                "spellcasting": {"ability": "int", "attack": 5, "dc": 13},
                "resources": {
                    "spell-slot-1": {"max": 2, "recharge": "long"},
                    "scroll-scroll-bolt": {"max": 1, "recharge": "never"},
                    "scroll-high-bolt": {"max": 1, "recharge": "never"}
                }
            },
            {
                "id": "diviner",
                "name": "Diviner",
                "kind": "pc",
                "side": "party",
                "level": 3,
                "ac": 14,
                "hp": 24,
                "speed": {"walk": 30},
                "init_bonus": 1,
                "prof": 2,
                "tags": ["divine-class"],
                "abilities": {"str": 10, "dex": 10, "con": 12, "int": 10, "wis": 16, "cha": 10},
                "spellcasting": {"ability": "wis", "attack": 5, "dc": 13},
                "resources": {
                    "spell-slot-1": {"max": 2, "recharge": "long"},
                    "scroll-scroll-bolt": {"max": 1, "recharge": "never"}
                }
            },
            {
                "id": "brute",
                "name": "Brute",
                "kind": "pc",
                "side": "party",
                "level": 3,
                "ac": 15,
                "hp": 30,
                "speed": {"walk": 30},
                "init_bonus": 0,
                "prof": 2,
                "abilities": {"str": 16, "dex": 12, "con": 14, "int": 8, "wis": 10, "cha": 10},
                "resources": {
                    "scroll-scroll-bolt": {"max": 1, "recharge": "never"}
                }
            },
            {
                "id": "dummy",
                "name": "Dummy",
                "kind": "monster",
                "side": "enemy",
                "ac": 10,
                "hp": 50,
                "speed": {"walk": 30},
                "init_bonus": 0,
                "abilities": {"str": 10, "dex": 10, "con": 10, "int": 10, "wis": 10, "cha": 10}
            }
        ],
        "encounters": [{
            "id": "scroll-test",
            "name": "Scroll Test",
            "scene": "arena",
            "party_zone": "floor",
            "members": [
                {"creature": "arcanist", "name": "Arcanist"},
                {"creature": "diviner", "name": "Diviner"},
                {"creature": "brute", "name": "Brute"},
                {"creature": "dummy", "name": "Dummy"}
            ]
        }]
    })
}

fn build_fixture(label: &str, seed: u64, turn_actor: &str) -> (Scratch, PathBuf, Context) {
    let scratch = Scratch::new(label);
    scratch.write(
        "campaign.yaml",
        "name: Scroll Fixtures\nruleset: \"5.5e-srd\"\nlibrary: [library]\nstate_dir: save/combat\n",
    );
    scratch.write(
        "library/all.json",
        &serde_json::to_string_pretty(&fixture_content()).expect("serialize fixture"),
    );
    let sources = ContentSources {
        campaign: Some(scratch.dir.join("campaign.yaml")),
        ..ContentSources::default()
    };
    let reg = sources.load().expect("load fixture content");
    let mut state = EncounterState::from_encounter(
        reg,
        &NewEncounter {
            encounter: "scroll-test".to_string(),
            party: Vec::new(),
            party_zone: None,
            adds: Vec::new(),
            in_lair: false,
        },
    )
    .expect("build encounter");
    let idx = state.find_index(turn_actor).expect("actor");
    let dummy = state.find_index("Dummy").expect("dummy");
    state.round = 1;
    state.initiative = vec![idx, dummy];
    state.turn = 0;
    let path = scratch.dir.join("save/combat/scroll.state.json");
    fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    state.save(&path).expect("save state");
    let ctx = Context {
        sources,
        state: Some(path.clone()),
        save: Some(scratch.dir.join("save")),
        seed: Some(seed),
        player: false,
    };
    (scratch, path, ctx)
}

fn scroll_req(who: &str, spell: &str, target: &str) -> CastRequest {
    CastRequest {
        who: who.to_string(),
        ability: spell.to_string(),
        targets: vec![target.to_string()],
        option: None,
        slot: None,
        amount: None,
        metamagic: None,
        material: None,
        ignore_components: false,
        confirm_manual: Some(false),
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
        scroll: true,
    }
}

#[test]
fn valid_scroll_spends_scroll_and_action_without_spending_spell_slot() {
    let (_scratch, path, ctx) = build_fixture("valid", 42, "Arcanist");
    let res = service::cast(&ctx, scroll_req("Arcanist", "scroll-bolt", "Dummy"))
        .expect("valid scroll casts");
    assert!(res.lines.iter().any(|l| l.contains("SCROLL CONSUMED")));
    let st = EncounterState::load(&path).expect("load state");
    let caster = &st.combatants[st.find_index("Arcanist").unwrap()];
    assert_eq!(caster.resources["spell-slot-1"].current, 2);
    assert_eq!(caster.resources["scroll-scroll-bolt"].current, 0);
    assert!(caster.action_used);
    let dummy = &st.combatants[st.find_index("Dummy").unwrap()];
    assert!(dummy.hp < 50);
}

#[test]
fn non_caster_and_wrong_class_list_fail_closed_with_zero_mutation() {
    let (_s1, p1, c1) = build_fixture("noncaster", 42, "Brute");
    let before1 = fs::read(&p1).expect("read");
    let err1 = service::cast(&c1, scroll_req("Brute", "scroll-bolt", "Dummy")).unwrap_err();
    assert!(err1.to_string().contains("cannot cast"), "{err1}");
    assert_eq!(fs::read(&p1).expect("read"), before1);

    let (_s2, p2, c2) = build_fixture("wrongclass", 42, "Diviner");
    let before2 = fs::read(&p2).expect("read");
    let err2 = service::cast(&c2, scroll_req("Diviner", "scroll-bolt", "Dummy")).unwrap_err();
    assert!(err2.to_string().contains("class list"), "{err2}");
    assert_eq!(fs::read(&p2).expect("read"), before2);
}

#[test]
fn higher_level_scroll_rolls_dc_10_plus_level_and_fizzles_or_resolves() {
    let mut saw_pass = false;
    let mut saw_fizzle = false;
    for seed in 1..=60 {
        let (_s, path, ctx) = build_fixture(&format!("hi-{seed}"), seed, "Arcanist");
        let res = service::cast(&ctx, scroll_req("Arcanist", "high-bolt", "Dummy"))
            .expect("higher-level scroll executes check");
        let st = EncounterState::load(&path).expect("load");
        let caster = &st.combatants[st.find_index("Arcanist").unwrap()];
        let dummy = &st.combatants[st.find_index("Dummy").unwrap()];
        assert_eq!(caster.resources["spell-slot-1"].current, 2);
        assert_eq!(caster.resources["scroll-high-bolt"].current, 0);
        assert!(caster.action_used);
        if res.lines.iter().any(|l| l.contains("SCROLL FIZZLED")) {
            saw_fizzle = true;
            assert_eq!(dummy.hp, 50, "fizzled scroll deals zero damage");
        } else if res.lines.iter().any(|l| l.contains("SCROLL CHECK PASSED")) {
            saw_pass = true;
            assert!(dummy.hp < 50, "passed scroll resolves damage");
        }
        if saw_pass && saw_fizzle {
            break;
        }
    }
    assert!(saw_pass, "expected at least one seed to pass DC 13 check");
    assert!(saw_fizzle, "expected at least one seed to fail DC 13 check");
}

#[test]
fn scroll_requires_stock_and_can_fall_back_to_generic_stock() {
    let (_scratch, path, ctx) = build_fixture("stock", 42, "Arcanist");
    let mut st = EncounterState::load(&path).unwrap();
    let idx = st.find_index("Arcanist").unwrap();
    let mut item = st.combatants[idx]
        .resources
        .remove("scroll-scroll-bolt")
        .unwrap();
    for _ in 0..2 {
        st.save(&path).unwrap();
        let before = std::fs::read(&path).unwrap();
        let err = service::cast(&ctx, scroll_req("Arcanist", "scroll-bolt", "Dummy")).unwrap_err();
        assert!(err.to_string().contains("no remaining scroll"), "{err}");
        assert_eq!(before, std::fs::read(&path).unwrap());
        item.current = 0;
        st.combatants[idx]
            .resources
            .insert("scroll-scroll-bolt".into(), item.clone());
    }
    item.current = 1;
    st.combatants[idx]
        .resources
        .insert("spell-scroll".into(), item);
    st.save(&path).unwrap();
    service::cast(&ctx, scroll_req("Arcanist", "scroll-bolt", "Dummy")).unwrap();
    let after = EncounterState::load(&path).unwrap();
    assert_eq!(after.combatants[idx].resources["spell-scroll"].current, 0);
}
