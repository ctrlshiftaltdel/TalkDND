//! Generic parts of the 53-EU / 11-axis CLI acceptance re-run: a process
//! runner, the verdict model and the weighted score.
//!
//! Nothing in this module knows any adventure, character or book name. The
//! per-EU scenarios live in `tests/acceptance.rs`; this module only knows the
//! fixed EU ids, their axes, the weights and the scoring rules from
//! `docs/decisions/2026-12-02-cli-final-release-acceptance.md` §3.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

/// One EU's rating. `M3` and `M35` both score 0.5; only `M3` counts against
/// the per-axis manual-effect cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    Pass,
    M3,
    M35,
    Fail,
    NotRun,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::M3 => "M3",
            Verdict::M35 => "M3.5",
            Verdict::Fail => "FAIL",
            Verdict::NotRun => "NOT_RUN",
        }
    }

    /// `s_e ∈ {1, 0.5, 0.5, 0, 0}`.
    pub fn score(self) -> f64 {
        match self {
            Verdict::Pass => 1.0,
            Verdict::M3 | Verdict::M35 => 0.5,
            Verdict::Fail | Verdict::NotRun => 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AxisSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub weight: u32,
    pub n: u32,
}

pub const AXES: [AxisSpec; 11] = [
    AxisSpec {
        id: "A1",
        name: "Session Boot, Ruleset & Chargen",
        weight: 10,
        n: 5,
    },
    AxisSpec {
        id: "A2",
        name: "Exploration, World Time & Travel",
        weight: 8,
        n: 5,
    },
    AxisSpec {
        id: "A3",
        name: "Social, Entities, Reveals & Guard",
        weight: 10,
        n: 6,
    },
    AxisSpec {
        id: "A4",
        name: "Combat Core",
        weight: 16,
        n: 8,
    },
    AxisSpec {
        id: "A5",
        name: "Spellcasting, Reactions, Counterspell & Long Cast",
        weight: 16,
        n: 7,
    },
    AxisSpec {
        id: "A6",
        name: "Advancement & Level-Up",
        weight: 8,
        n: 4,
    },
    AxisSpec {
        id: "A7",
        name: "Continuity, Checkpoints & Integrity",
        weight: 9,
        n: 4,
    },
    AxisSpec {
        id: "A8",
        name: "Multi-Session Long Campaign",
        weight: 6,
        n: 4,
    },
    AxisSpec {
        id: "A9",
        name: "Content Check, Isolation & FULL Packs",
        weight: 7,
        n: 5,
    },
    AxisSpec {
        id: "A10",
        name: "Automation & Player Agency",
        weight: 6,
        n: 3,
    },
    AxisSpec {
        id: "A11",
        name: "Secrecy & Knowledge Filtering",
        weight: 4,
        n: 2,
    },
];

/// All 53 EU ids, in axis order. The denominator never shrinks.
pub const EUS: [&str; 53] = [
    "A1-01", "A1-02", "A1-03", "A1-04", "A1-05", "A2-01", "A2-02", "A2-03", "A2-04", "A2-05",
    "A3-01", "A3-02", "A3-03", "A3-04", "A3-05", "A3-06", "A4-01", "A4-02", "A4-03", "A4-04",
    "A4-05", "A4-06", "A4-07", "A4-08", "A5-01", "A5-02", "A5-03", "A5-04", "A5-05", "A5-06",
    "A5-07", "A6-01", "A6-02", "A6-03", "A6-04", "A7-01", "A7-02", "A7-03", "A7-04", "A8-01",
    "A8-02", "A8-03", "A8-04", "A9-01", "A9-02", "A9-03", "A9-04", "A9-05", "A10-01", "A10-02",
    "A10-03", "A11-01", "A11-02",
];

pub fn axis_of(eu: &str) -> Option<&'static AxisSpec> {
    let prefix = eu.split('-').next()?;
    AXES.iter().find(|axis| axis.id == prefix)
}

#[derive(Debug, Clone)]
pub struct AxisReport {
    pub id: &'static str,
    pub name: &'static str,
    pub weight: u32,
    pub n: u32,
    pub pass: u32,
    pub m3: u32,
    pub m35: u32,
    pub fail: u32,
    pub not_run: u32,
    /// `floor(0.2 * n)`; only `M3` counts against it.
    pub m3_cap: u32,
    pub rate: f64,
    pub contribution: f64,
}

impl AxisReport {
    pub fn cap_ok(&self) -> bool {
        self.m3 <= self.m3_cap
    }
}

#[derive(Debug, Clone)]
pub struct Report {
    pub total: u32,
    pub pass: u32,
    pub m3: u32,
    pub m35: u32,
    pub fails: u32,
    pub not_runs: u32,
    pub score: f64,
    pub axes: Vec<AxisReport>,
}

impl Report {
    /// `total=53, fails=0, not_run=0, S=95.4738`
    pub fn summary_line(&self) -> String {
        format!(
            "total={}, fails={}, not_run={}, S={:.4}",
            self.total, self.fails, self.not_runs, self.score
        )
    }

    /// Everything that must make the acceptance run fail.
    pub fn failure_reasons(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.fails > 0 {
            out.push(format!("{} EU(s) FAILED", self.fails));
        }
        if self.not_runs > 0 {
            out.push(format!("{} EU(s) NOT_RUN", self.not_runs));
        }
        for axis in &self.axes {
            if !axis.cap_ok() {
                out.push(format!(
                    "{} has {} M3 entries, cap floor(0.2 * {}) = {}",
                    axis.id, axis.m3, axis.n, axis.m3_cap
                ));
            }
        }
        if self.score < 90.0 {
            out.push(format!("S={:.4} is below the 90.00 pass line", self.score));
        }
        out
    }

    pub fn passed(&self) -> bool {
        self.failure_reasons().is_empty()
    }
}

/// Score a complete verdict table. Missing ids count as `NOT_RUN` so the
/// denominator is always 53.
pub fn evaluate(verdicts: &BTreeMap<String, Verdict>) -> Report {
    let mut axes = Vec::with_capacity(AXES.len());
    let mut total = 0u32;
    let mut pass = 0u32;
    let mut m3 = 0u32;
    let mut m35 = 0u32;
    let mut fails = 0u32;
    let mut not_runs = 0u32;
    let mut score = 0.0;

    for spec in AXES {
        let mut a_pass = 0u32;
        let mut a_m3 = 0u32;
        let mut a_m35 = 0u32;
        let mut a_fail = 0u32;
        let mut a_not_run = 0u32;
        let mut eu_score = 0.0;

        for eu in EUS
            .iter()
            .filter(|eu| axis_of(eu).map(|axis| axis.id) == Some(spec.id))
        {
            let verdict = verdicts.get(*eu).copied().unwrap_or(Verdict::NotRun);
            match verdict {
                Verdict::Pass => a_pass += 1,
                Verdict::M3 => a_m3 += 1,
                Verdict::M35 => a_m35 += 1,
                Verdict::Fail => a_fail += 1,
                Verdict::NotRun => a_not_run += 1,
            }
            eu_score += verdict.score();
        }

        let n = spec.n;
        let counted = a_pass + a_m3 + a_m35 + a_fail + a_not_run;
        debug_assert_eq!(counted, n);
        let rate = eu_score / f64::from(n);
        let contribution = f64::from(spec.weight) * rate;

        axes.push(AxisReport {
            id: spec.id,
            name: spec.name,
            weight: spec.weight,
            n,
            pass: a_pass,
            m3: a_m3,
            m35: a_m35,
            fail: a_fail,
            not_run: a_not_run,
            m3_cap: (n * 20) / 100,
            rate,
            contribution,
        });

        total += n;
        pass += a_pass;
        m3 += a_m3;
        m35 += a_m35;
        fails += a_fail;
        not_runs += a_not_run;
        score += contribution;
    }

    Report {
        total,
        pass,
        m3,
        m35,
        fails,
        not_runs,
        score,
        axes,
    }
}

#[derive(Debug, Clone)]
pub struct CmdOut {
    pub argv: Vec<String>,
    /// `None` means the process was killed by a signal.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CmdOut {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    pub fn code_label(&self) -> String {
        self.code
            .map(|code| code.to_string())
            .unwrap_or_else(|| "signal".to_string())
    }

    pub fn combined(&self) -> String {
        if self.stderr.trim().is_empty() {
            self.stdout.clone()
        } else if self.stdout.trim().is_empty() {
            self.stderr.clone()
        } else {
            format!("{}\n{}", self.stdout, self.stderr)
        }
    }

    /// Short, line-bounded output for a failure report.
    pub fn excerpt(&self, max_lines: usize) -> String {
        let combined = self.combined();
        let mut lines: Vec<&str> = combined.lines().collect();
        if lines.len() > max_lines {
            lines.truncate(max_lines);
            lines.push("…");
        }
        lines.join("\n")
    }
}

/// Runs the two CLIs with a closed environment and records every invocation.
pub struct Runner {
    root: PathBuf,
    talk: PathBuf,
    combat: PathBuf,
    seed: u64,
    records: RefCell<Vec<CmdOut>>,
}

impl Runner {
    pub fn new(root: PathBuf, talk: PathBuf, combat: PathBuf, seed: u64) -> Self {
        Self {
            root,
            talk,
            combat,
            seed,
            records: RefCell::new(Vec::new()),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn save_dir(&self, save: &str) -> PathBuf {
        self.root.join("Saves").join(save)
    }

    pub fn campaign(&self, save: &str) -> PathBuf {
        self.save_dir(save).join("combat").join("campaign.yaml")
    }

    pub fn mark(&self) -> usize {
        self.records.borrow().len()
    }

    pub fn records_since(&self, mark: usize) -> Vec<CmdOut> {
        self.records.borrow()[mark..].to_vec()
    }

    /// `talkdnd` before a save exists (`--save` is not passed).
    pub fn talk_no_save(&self, args: &[&str]) -> CmdOut {
        let mut argv = vec![
            "--root".to_string(),
            self.root.display().to_string(),
            "--seed".to_string(),
            self.seed.to_string(),
        ];
        argv.extend(args.iter().map(|arg| (*arg).to_string()));
        self.run(&self.talk, argv)
    }

    /// `talkdnd` with the global options before the subcommand.
    pub fn talk(&self, save: &str, args: &[&str]) -> CmdOut {
        self.talk_seeded(save, self.seed, args)
    }

    /// `talkdnd` with an explicit deterministic seed.
    pub fn talk_seeded(&self, save: &str, seed: u64, args: &[&str]) -> CmdOut {
        let mut argv = vec![
            "--root".to_string(),
            self.root.display().to_string(),
            "--save".to_string(),
            save.to_string(),
            "--seed".to_string(),
            seed.to_string(),
        ];
        argv.extend(args.iter().map(|arg| (*arg).to_string()));
        self.run(&self.talk, argv)
    }

    /// `combat-sim` with campaign, save, state and seed before the subcommand.
    pub fn combat(&self, save: &str, state: &str, globals: &[&str], args: &[&str]) -> CmdOut {
        self.combat_seeded(save, state, self.seed, globals, args)
    }

    /// `combat-sim` with an explicit deterministic seed.
    pub fn combat_seeded(
        &self,
        save: &str,
        state: &str,
        seed: u64,
        globals: &[&str],
        args: &[&str],
    ) -> CmdOut {
        let mut argv = vec![
            "--campaign".to_string(),
            self.campaign(save).display().to_string(),
            "--save".to_string(),
            self.save_dir(save).display().to_string(),
            "--state".to_string(),
            state.to_string(),
            "--seed".to_string(),
            seed.to_string(),
        ];
        argv.extend(globals.iter().map(|arg| (*arg).to_string()));
        argv.extend(args.iter().map(|arg| (*arg).to_string()));
        self.run(&self.combat, argv)
    }

    /// `combat-sim` for commands that take no encounter state (`content check`).
    pub fn combat_no_state(&self, save: &str, args: &[&str]) -> CmdOut {
        let mut argv = vec![
            "--campaign".to_string(),
            self.campaign(save).display().to_string(),
            "--save".to_string(),
            self.save_dir(save).display().to_string(),
            "--seed".to_string(),
            self.seed.to_string(),
        ];
        argv.extend(args.iter().map(|arg| (*arg).to_string()));
        self.run(&self.combat, argv)
    }

    /// Version line for one binary (no root/save/seed).
    pub fn version(&self, want_combat: bool) -> CmdOut {
        let program = if want_combat {
            &self.combat
        } else {
            &self.talk
        };
        self.run(program, vec!["--version".to_string()])
    }

    fn run(&self, program: &Path, argv: Vec<String>) -> CmdOut {
        let mut cmd = Command::new(program);
        cmd.args(&argv);
        cmd.current_dir(&self.root);
        for (key, _) in std::env::vars_os() {
            let key = key.to_string_lossy();
            if key.starts_with("TALKDND_") || key.starts_with("COMBAT_SIM_") {
                cmd.env_remove(key.as_ref());
            }
        }
        let output = cmd
            .output()
            .unwrap_or_else(|err| panic!("failed to run {}: {err}", program.display()));
        let out = CmdOut {
            argv,
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        self.records.borrow_mut().push(out.clone());
        out
    }
}

pub fn expect_code(out: &CmdOut, want: i32) -> Result<(), String> {
    if out.code == Some(want) {
        Ok(())
    } else {
        Err(format!(
            "expected exit {want}, got {}\n  command: {}\n  output:\n{}",
            out.code_label(),
            out.argv.join(" "),
            out.excerpt(20)
        ))
    }
}

pub fn expect_contains(out: &CmdOut, needle: &str) -> Result<(), String> {
    if out.combined().contains(needle) {
        Ok(())
    } else {
        Err(format!(
            "output does not contain {needle:?}\n  command: {}\n  exit: {}\n  output:\n{}",
            out.argv.join(" "),
            out.code_label(),
            out.excerpt(20)
        ))
    }
}

pub fn expect_not_contains(out: &CmdOut, needle: &str) -> Result<(), String> {
    if out.combined().contains(needle) {
        Err(format!(
            "output unexpectedly contains {needle:?}\n  command: {}\n  exit: {}\n  output:\n{}",
            out.argv.join(" "),
            out.code_label(),
            out.excerpt(20)
        ))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baseline() -> BTreeMap<String, Verdict> {
        let m3 = ["A2-05", "A3-06", "A5-06"];
        let m35 = ["A6-04", "A8-03"];
        EUS.iter()
            .map(|eu| {
                let verdict = if m3.contains(eu) {
                    Verdict::M3
                } else if m35.contains(eu) {
                    Verdict::M35
                } else {
                    Verdict::Pass
                };
                ((*eu).to_string(), verdict)
            })
            .collect()
    }

    #[test]
    fn baseline_scores_exact_fraction() {
        let report = evaluate(&baseline());
        assert_eq!(report.total, 53);
        assert_eq!(report.pass, 48);
        assert_eq!(report.m3, 3);
        assert_eq!(report.m35, 2);
        assert_eq!(report.fails, 0);
        assert_eq!(report.not_runs, 0);
        assert!((report.score - 40099.0 / 420.0).abs() < 1e-9);
        assert_eq!(format!("{:.4}", report.score), "95.4738");
        assert_eq!(
            report.summary_line(),
            "total=53, fails=0, not_run=0, S=95.4738"
        );
        assert!(report.passed());
        for axis in &report.axes {
            assert!(axis.cap_ok(), "{} over cap", axis.id);
        }
    }

    #[test]
    fn one_pass_degraded_to_fail_fails_and_drops_score() {
        let mut table = baseline();
        table.insert("A4-01".to_string(), Verdict::Fail);
        let report = evaluate(&table);
        assert_eq!(report.fails, 1);
        assert!(!report.passed());
        assert!(report.score < 95.47);
        assert!(report.summary_line().contains("fails=1"));
    }

    #[test]
    fn m3_over_axis_cap_fails() {
        let mut table = baseline();
        // A11 has n=2, so floor(0.2*n) = 0: a single M3 is already over cap.
        table.insert("A11-01".to_string(), Verdict::M3);
        let report = evaluate(&table);
        let a11 = report.axes.iter().find(|axis| axis.id == "A11").unwrap();
        assert_eq!(a11.m3, 1);
        assert_eq!(a11.m3_cap, 0);
        assert!(!a11.cap_ok());
        assert!(!report.passed());
        assert!(report
            .failure_reasons()
            .iter()
            .any(|reason| reason.contains("A11")));
    }

    #[test]
    fn not_run_is_counted_and_blocks() {
        let mut table = baseline();
        table.insert("A4-01".to_string(), Verdict::NotRun);
        let report = evaluate(&table);
        assert_eq!(report.not_runs, 1);
        assert_eq!(report.fails, 0);
        assert!(!report.passed());
        assert!(report.score < 95.47);
        assert!(report.summary_line().contains("not_run=1"));
    }

    #[test]
    fn missing_ids_are_not_run() {
        let mut table = baseline();
        table.remove("A9-04");
        let report = evaluate(&table);
        assert_eq!(report.not_runs, 1);
        assert_eq!(report.total, 53);
    }
}
