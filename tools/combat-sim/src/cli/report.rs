use super::*;

// Name resolution and the status projection live in the service layer.
pub(super) use crate::service::names::{canonical_index, canonical_name};

pub(super) fn print_lines(lines: &[String]) {
    for line in lines {
        println!("{line}");
    }
}

// ---------------------------------------------------------------------------
// Read-only commands and status rendering
// ---------------------------------------------------------------------------

/// Render the service status projection: JSON when requested, text otherwise.
pub(super) fn print_status(ctx: &crate::service::Context, json: bool, hide_dc: bool) -> Result<()> {
    let response = crate::service::status(ctx, crate::service::StatusRequest { json, hide_dc })?;
    match response.json {
        Some(value) => println!("{}", serde_json::to_string_pretty(&value)?),
        None => print_lines(&response.lines),
    }
    Ok(())
}

/// Render the read-only `zone list` projection: JSON array or text lines.
pub(super) fn print_zone_list(ctx: &crate::service::Context, json: bool) -> Result<()> {
    let response = crate::service::zone_list(ctx, json)?;
    match response.json {
        Some(value) => println!("{}", serde_json::to_string_pretty(&value)?),
        None => print_lines(&response.lines),
    }
    Ok(())
}

pub(super) fn print_log(
    state_path: &Path,
    tail: Option<usize>,
    player: bool,
    hide_dc: bool,
    mask: &crate::player::PlayerMask,
) -> Result<()> {
    let state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    let start = match tail {
        Some(tail) => state.log.len().saturating_sub(tail),
        None => 0,
    };
    let replacements = if player {
        mask.replacements(&state)
    } else {
        Vec::new()
    };
    for line in &state.log[start..] {
        let line = mask.line(line, &replacements);
        println!(
            "{}",
            if hide_dc {
                crate::player::hide_dcs(&line)
            } else {
                line
            }
        );
    }
    Ok(())
}

pub(super) fn print_scene(state_path: &Path) -> Result<()> {
    let state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    for line in engine::scene_text(&state) {
        println!("{line}");
    }
    Ok(())
}

pub(super) fn print_map(
    state_path: &Path,
    player: bool,
    json: bool,
    radius: Option<i32>,
    center: Option<String>,
    mask: &crate::player::PlayerMask,
) -> Result<()> {
    let state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    let report = engine::render_map(
        &state,
        mask,
        &engine::MapOptions {
            player,
            radius,
            center,
        },
    )?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_lines(&report.render_lines());
    }
    Ok(())
}

pub(super) fn print_turn_brief(state_path: &Path, who: Option<String>, json: bool) -> Result<()> {
    let state = EncounterState::load(state_path)
        .with_context(|| format!("failed to load state {}", state_path.display()))?;
    let report = engine::build_turn_brief(&state, who.as_deref())?;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_lines(&report.render_lines());
    }
    Ok(())
}
