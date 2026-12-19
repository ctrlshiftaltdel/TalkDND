use super::*;
pub fn render(cf: &CharFile, m: Option<&Member>) -> String {
    render_with(cf, m, None)
}

/// Render the player-facing sheet. `ledger` supplies unidentified item
/// appearances: the structured `Item.name` and `Item.original` stay unchanged,
/// only the Markdown inventory table is masked. DM-facing commands still show
/// the real inventory.
pub fn render_with(
    cf: &CharFile,
    m: Option<&Member>,
    ledger: Option<&crate::identify::Ledger>,
) -> String {
    let mut md = cf.body_md.trim_end().to_string();
    md += "\n\n";
    md += BEGIN;
    md += "\n\n## 角色选项\n\n";
    md += &controller_line(cf.controller());
    if cf.is_multiclass() {
        let detail: Vec<String> = cf
            .classes
            .iter()
            .map(|c| match &c.subclass {
                Some(sub) if !sub.trim().is_empty() => format!("{} {}（{sub}）", c.id, c.level),
                _ => format!("{} {}", c.id, c.level),
            })
            .collect();
        md += &format!("- **职业**：{}\n", detail.join(" / "));
    } else if let Some(sub) = cf.info.get("subclass").filter(|s| !s.trim().is_empty()) {
        md += &format!("- **子职**：{sub}\n");
    }
    let info = |k: &str| cf.info.get(k).cloned().unwrap_or_else(|| "—".into());
    if let Some(s) = &cf.fighting_style {
        let (n, e) = options::style(s)
            .map(|x| (format!("{}（{}）", x.zh, x.name), x.effect.clone()))
            .unwrap_or((s.clone(), "由 DM 按书裁定".into()));
        md += &format!("- **战斗风格**：{n}——{e}\n");
    }
    md += &format!("- **背景**：{}\n", info("background"));
    md += &format!("- **阵营**：{}\n", info("alignment"));
    md += &format!("- **专长**：{}\n", md_list(&cf.feats));
    md += &format!("- **语言**：{}\n", md_list(&cf.languages));
    md += &format!("- **工具**：{}\n", md_list(&cf.tools));
    for (k, zh) in [
        ("traits", "性格特点"),
        ("ideals", "理想"),
        ("bonds", "牵绊"),
        ("flaws", "缺点"),
        ("appearance", "外貌"),
        ("allies", "盟友与组织"),
        ("backstory", "背景故事"),
    ] {
        if let Some(v) = cf.info.get(k) {
            md += &format!("- **{zh}**：{v}\n");
        }
    }
    if !cf.features.is_empty() {
        md += "\n### 其他特性与特质\n\n";
        for f in &cf.features {
            md += &format!("- {f}\n");
        }
    }
    md += "\n## 当前状态\n\n";
    md += &format!("- {}\n", status_line(cf, m));
    if let Some(m) = m {
        if !m.resources.is_empty() {
            md += "- **资源**：";
            md += &m
                .resources
                .iter()
                .map(|(k, r)| format!("{k} {}/{}", r.current, r.max))
                .collect::<Vec<_>>()
                .join("　");
            md += "\n";
        }
    }
    md += "\n## 物品栏\n\n";
    if cf.inventory.is_empty() {
        md += "- （空）\n";
    } else {
        md += "| 物品 | 数量 | 状态 |\n|------|------|------|\n";
        for it in &cf.inventory {
            let mut st = Vec::new();
            if it.equipped {
                st.push("已装备".to_string());
            }
            if it.attuned {
                st.push("已同调".into());
            }
            if it.ammo {
                st.push("弹药".into());
            }
            if it.bonus != 0 {
                st.push(format!("{:+}", it.bonus));
            }
            if it.ac_bonus != 0 {
                st.push(format!("AC {:+}", it.ac_bonus));
            }
            if let Some(c) = &it.charges {
                st.push(format!("充能 {}/{}", c.current, c.max));
            }
            if it.broken {
                st.push("已损坏".into());
            }
            md += &format!(
                "| {} | {} | {} |\n",
                item_display_name(it, ledger),
                it.qty,
                if st.is_empty() {
                    "—".into()
                } else {
                    st.join("、")
                }
            );
        }
    }
    md += "\n金钱见 `talkdnd loot show`（progress.yaml 钱袋）。\n";
    if !cf.notes.is_empty() {
        md += "\n## 笔记\n\n";
        for n in &cf.notes {
            md += &format!("- {n}\n");
        }
    }
    md += "\n## DM 备注\n\n";
    md += if cf.dm_notes.trim().is_empty() {
        "—\n".to_string()
    } else {
        format!("{}\n", cf.dm_notes.trim())
    }
    .as_str();
    md += "\n## 战斗数据块（combat-sim）\n\n> 由 `talkdnd char` 从 sheets/ 生成，与上文一致。\n\n```combat yaml\n";
    md += &emit_block(&cf.combat);
    md += "```\n\n";
    md += END;
    md += "\n";
    if !cf.tail_md.trim().is_empty() {
        md += "\n";
        md += cf.tail_md.trim();
        md += "\n";
    }
    md
}

/// Player-facing inventory name. An unidentified item with a registered
/// original id shows its appearance (or a generic fallback); everything else
/// keeps its real name.
fn item_display_name(it: &Item, ledger: Option<&crate::identify::Ledger>) -> String {
    let Some(ledger) = ledger else {
        return if it.original.is_some() {
            "一件未鉴定的物品".into()
        } else {
            it.name.clone()
        };
    };
    let original = it.original.as_deref().unwrap_or("");
    match crate::identify::lookup(ledger, &[it.name.as_str(), original]) {
        Some(e) if e.identified => it.name.clone(),
        Some(e) => e
            .appearance
            .as_deref()
            .map(str::trim)
            .filter(|a| !a.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                if it.original.is_some() {
                    "一件未鉴定的物品".into()
                } else {
                    it.name.clone()
                }
            }),
        None => {
            if it.original.is_some() {
                "一件未鉴定的物品".into()
            } else {
                it.name.clone()
            }
        }
    }
}

/// The first line of the generated part: who runs this party member.
pub fn controller_line(controller: &str) -> String {
    format!("- **操控**：{}\n", controller_label(controller))
}

pub fn status_line(cf: &CharFile, m: Option<&Member>) -> String {
    let ac = get_i(&cf.combat, "ac").unwrap_or(10);
    let mut s = match m {
        Some(m) => {
            let mut s = format!("{} HP {}/{}", cf.name, m.hp, m.max_hp);
            if m.temp_hp > 0 {
                s += &format!(" (+{} 临时)", m.temp_hp);
            }
            if m.dead {
                s += " 死亡";
            } else if m.hp <= 0 {
                s += &format!(
                    " 倒地（死亡豁免 {}成功/{}失败{}）",
                    m.death_saves.successes,
                    m.death_saves.failures,
                    if m.death_saves.stable {
                        "，已稳定"
                    } else {
                        ""
                    }
                );
            }
            s
        }
        None => format!("{} HP {}/{}", cf.name, cf.max_hp(), cf.max_hp()),
    };
    s += &format!(" | AC {ac}");
    if let Some(m) = m {
        let slots: Vec<String> = m
            .resources
            .iter()
            .filter(|(k, _)| k.starts_with("spell-slot-"))
            .map(|(k, r)| format!("{}:{}/{}", &k[11..], r.current, r.max))
            .collect();
        if let Some(sp) = m.resources.get("spell-points") {
            s += &format!(" | 法术点 {}/{}", sp.current, sp.max);
        }
        if !slots.is_empty() {
            s += &format!(" | 法术位 {}", slots.join(" "));
        }
        if let Some(pact) = m.resources.get("pact-slot") {
            s += &format!(" | 契约位 {}/{}", pact.current, pact.max);
        }
        if !m.conditions.is_empty() {
            s += &format!(
                " | 状态 {}",
                m.conditions
                    .iter()
                    .map(|c| c.condition.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            );
        }
    }
    if cf.exhaustion > 0 {
        s += &format!(" | 力竭 {}", cf.exhaustion);
    }
    if cf.inspiration {
        s += " | 激励";
    }
    s
}
