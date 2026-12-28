//! In-memory knowledge index and builder across save, SRD, and book layers.

use super::*;

// ------------------------------------------------------------------ index

pub(super) struct Index {
    pub(super) entries: Vec<RawEntry>,
    pub(super) by_id: BTreeMap<String, usize>,
    /// The same read-only term set used by `guard`, kept for generic errors.
    pub(super) terms: Vec<secret::Term>,
}

impl Index {
    pub(super) fn build(root: &Path, save: &Path) -> Result<Self> {
        Self::build_scoped(root, save, Scope::All)
    }

    pub(super) fn build_scoped(root: &Path, save: &Path, scope: Scope) -> Result<Self> {
        let all = scope == Scope::All;
        let mut b = Builder::new(root, save);
        if all || scope == Scope::Save {
            b.add_save()?;
        }
        if all || scope == Scope::Original {
            b.add_original()?;
        }
        if all {
            // There is no `--scope ruling`; rulings are part of the whole view.
            b.add_rulings()?;
        }
        if all || scope == Scope::Srd {
            b.add_srd()?;
        }
        if all || scope == Scope::Book {
            b.add_books()?;
        }
        if all || scope == Scope::Adventure {
            b.add_adventure()?;
        }
        let terms = secret_terms(root, save)?;
        b.apply_secret_filter(&terms)?;
        let mut entries: Vec<RawEntry> = b.map.into_values().collect();
        entries.sort_by(|a, b| {
            (authority_rank(&a.entry.authority), a.entry.id.as_str())
                .cmp(&(authority_rank(&b.entry.authority), b.entry.id.as_str()))
        });
        let by_id = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.entry.id.clone(), i))
            .collect();
        Ok(Self {
            entries,
            by_id,
            terms,
        })
    }

    pub(super) fn by_id(&self, id: &str) -> Option<&RawEntry> {
        self.by_id.get(id).map(|i| &self.entries[*i])
    }

    pub(super) fn is_secret(&self, text: &str) -> bool {
        let hay = text.to_lowercase();
        self.terms
            .iter()
            .any(|t| contains_term(&hay, &t.term.to_lowercase()))
    }
}

pub(super) fn unknown_id_error(index: &Index, id: &str) -> anyhow::Error {
    if index.is_secret(id) {
        anyhow!("未知或不可输出的知识 id；先用 `talkdnd knowledge search` 找到条目")
    } else {
        anyhow!("未知的知识 id `{id}`；先用 `talkdnd knowledge search` 找到条目")
    }
}

pub(super) struct RawEntry {
    pub(super) entry: Entry,
    /// Full, bounded body used by `get`.
    pub(super) body: String,
    /// Normalised title + id + body for search.
    pub(super) search_text: String,
    /// Lower-case title + id + body for the secret-term filter.
    pub(super) secret_text: String,
    /// Entries on the same adventure page share this key.
    pub(super) group: String,
    /// True when an unrevealed secret term occurs in the text. Such an entry
    /// is never returned, not even with `--include-hidden`.
    pub(super) blocked: bool,
}

struct Builder<'a> {
    root: &'a Path,
    save: &'a Path,
    map: BTreeMap<String, RawEntry>,
}

impl<'a> Builder<'a> {
    fn new(root: &'a Path, save: &'a Path) -> Self {
        Self {
            root,
            save,
            map: BTreeMap::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        id: String,
        authority: &str,
        title: &str,
        citation: String,
        body: String,
        visibility: &str,
        group: String,
    ) {
        if self.map.contains_key(&id) {
            return;
        }
        let title = sanitize_text(self.root, self.save, title);
        let body = clip(&sanitize_text(self.root, self.save, &body), GET_CAP);
        let known = visibility == "player";
        let excerpt = clip(&strip_heading(&body), EXCERPT_CAP);
        let authority_string = authority.to_string();
        let entry = Entry {
            id: id.clone(),
            authority: authority_string,
            title: title.clone(),
            citation,
            excerpt: if excerpt.is_empty() {
                title.clone()
            } else {
                excerpt
            },
            known,
            visibility: visibility.to_string(),
            via: String::new(),
        };
        let search_text = adventure::normalize_for_search(&format!("{} {} {}", title, id, body));
        let secret_text = format!("{} {} {}", title, id, body).to_lowercase();
        self.map.insert(
            id,
            RawEntry {
                entry,
                body,
                search_text,
                secret_text,
                group,
                blocked: false,
            },
        );
    }

    fn add_save(&mut self) -> Result<()> {
        let root = self.root;
        let save = self.save;
        let entities = load_entities(root, save)?;
        for e in &entities.entities {
            let visibility = if e.dm_only { "dm" } else { "player" };
            let aliases = if e.aliases.is_empty() {
                "（无）".to_string()
            } else {
                e.aliases.join("、")
            };
            let body = format!(
                "{}（{}） 类型：{}；别名：{}；首见：{}；状态：{}",
                e.name,
                e.id,
                e.kind,
                aliases,
                if e.first_seen.is_empty() {
                    "（未记录）"
                } else {
                    &e.first_seen
                },
                if e.status.is_empty() {
                    "active"
                } else {
                    &e.status
                }
            );
            self.add(
                format!("save:entity:{}", e.id),
                "save",
                &e.name,
                format!("{} · {}", save_rel(root, save, entity::FILE), e.id),
                body,
                visibility,
                String::new(),
            );
        }

        let memories = load_memory(root, save)?;
        for m in &memories.entries {
            let visibility = if m.source == "player-confirmed" {
                "player"
            } else {
                "dm"
            };
            let tags = if m.tags.is_empty() {
                String::new()
            } else {
                format!("；标签：{}", m.tags.join("、"))
            };
            let body = format!(
                "{}（{}，{}，{}）{}",
                m.text, m.id, m.source, m.added_at, tags
            );
            self.add(
                format!("save:memory:{}", m.id),
                "save",
                &clip(&m.text, 80),
                format!("{} · {}", save_rel(root, save, memory::FILE), m.id),
                body,
                visibility,
                String::new(),
            );
        }

        let reveals = load_reveals(root, save)?;
        for f in &reveals.facts {
            let tags = if f.tags.is_empty() {
                String::new()
            } else {
                format!("；标签：{}", f.tags.join("、"))
            };
            let body = format!(
                "#{} {}（来源：{}，{}）{}",
                f.n,
                f.fact,
                if f.source.is_empty() {
                    "未记录"
                } else {
                    &f.source
                },
                f.date,
                tags
            );
            self.add(
                format!("save:reveal:{}", f.n),
                "save",
                &clip(&f.fact, 80),
                format!("{} · #{}", save_rel(root, save, reveal::FILE), f.n),
                body,
                "player",
                String::new(),
            );
        }

        let relations = load_relations(root, save)?;
        for r in &relations.relations {
            let visibility = if r.dm_only || relation_has_dm_endpoint(&entities, r) {
                "dm"
            } else {
                "player"
            };
            let from = graph::display_endpoint(save, &entities, &r.from);
            let to = graph::display_endpoint(save, &entities, &r.to);
            let mut body = format!("{} {} → {}；自 {}", r.kind, from, to, r.since_session);
            if !r.until_session.is_empty() {
                body += &format!("；至 {}", r.until_session);
            }
            if !r.source.is_empty() {
                body += &format!("；来源 {}", r.source);
            }
            if !r.note.is_empty() {
                body += &format!("；备注 {}", r.note);
            }
            self.add(
                format!("save:relation:{}", r.id),
                "save",
                &format!("{}：{} → {}", r.kind, from, to),
                format!("{} · {}", save_rel(root, save, graph::FILE), r.id),
                body,
                visibility,
                String::new(),
            );
        }

        if let Some(sb) = load_sandbox(root, save)? {
            if !sb.town.name.is_empty() || !sb.town.summary.is_empty() || !sb.town.vibe.is_empty() {
                let title = if sb.town.name.is_empty() {
                    "起始城镇"
                } else {
                    sb.town.name.as_str()
                };
                let mut body = format!("起始城镇：{title}");
                if !sb.town.summary.is_empty() {
                    body += &format!(" — {}", sb.town.summary);
                }
                if !sb.town.vibe.is_empty() {
                    body += &format!("；氛围：{}", sb.town.vibe);
                }
                self.add(
                    "save:sandbox:town".to_string(),
                    "save",
                    title,
                    format!("{} · town", save_rel(root, save, sandbox::FILE)),
                    body,
                    "player",
                    String::new(),
                );
            }
            if !sb.crisis.title.is_empty()
                || !sb.crisis.summary.is_empty()
                || !sb.crisis.stakes.is_empty()
            {
                let title = if sb.crisis.title.is_empty() {
                    "当前危机"
                } else {
                    sb.crisis.title.as_str()
                };
                let mut body = format!("当前危机：{title}");
                if !sb.crisis.summary.is_empty() {
                    body += &format!(" — {}", sb.crisis.summary);
                }
                if !sb.crisis.stakes.is_empty() {
                    body += &format!("；后果：{}", sb.crisis.stakes);
                }
                if !sb.crisis.urgency.is_empty() {
                    body += &format!("；紧迫度：{}", sb.crisis.urgency);
                }
                self.add(
                    "save:sandbox:crisis".to_string(),
                    "save",
                    title,
                    format!("{} · crisis", save_rel(root, save, sandbox::FILE)),
                    body,
                    "player",
                    String::new(),
                );
            }
            for poi in &sb.pois {
                let dist = if poi.distance.is_empty() {
                    "近郊"
                } else {
                    poi.distance.as_str()
                };
                let mut body = format!("{}（{}，{}｜{}）", poi.name, poi.id, poi.status.zh(), dist);
                if !poi.hook.is_empty() {
                    body += &format!(" — {}", poi.hook);
                }
                self.add(
                    format!("save:sandbox:poi:{}", poi.id),
                    "save",
                    &poi.name,
                    format!("{} · {}", save_rel(root, save, sandbox::FILE), poi.id),
                    body,
                    "player",
                    String::new(),
                );
            }
            for fact in &sb.facts {
                let mut body = format!("{}（{}，共创：{}）", fact.text, fact.id, fact.by);
                if !fact.scene.is_empty() {
                    body += &format!("；场景：{}", fact.scene);
                }
                if !fact.recorded.is_empty() {
                    body += &format!("；{}", fact.recorded);
                }
                self.add(
                    format!("save:sandbox:fact:{}", fact.id),
                    "save",
                    &clip(&fact.text, 80),
                    format!("{} · {}", save_rel(root, save, sandbox::FILE), fact.id),
                    body,
                    "player",
                    String::new(),
                );
            }
        }

        let clocks_file = load_clocks(root, save)?;
        for c in &clocks_file.clocks {
            let visibility = if c.dm_only { "dm" } else { "player" };
            let mut body = format!(
                "{}（{}） {}；状态：{}",
                c.name,
                c.id,
                c.bar(),
                c.status.zh()
            );
            if !c.faction.is_empty() {
                body += &format!("；势力：{}", c.faction);
            }
            if let Some(d) = c.cadence_days {
                body += &format!("；每 {d} 天自动 +1");
            }
            if !c.consequence.is_empty() {
                body += &format!("；后果：{}", c.consequence);
            }
            if !c.notes.is_empty() {
                body += &format!("；备注：{}", c.notes);
            }
            self.add(
                format!("save:clock:{}", c.id),
                "save",
                &c.name,
                format!("{} · {}", save_rel(root, save, clocks::FILE), c.id),
                body,
                visibility,
                String::new(),
            );
        }
        Ok(())
    }

    fn add_original(&mut self) -> Result<()> {
        let root = self.root;
        let save = self.save;
        let ledger = load_original(root, save)?;
        let reveals = load_reveals(root, save)?;
        let revealed: BTreeSet<String> = reveals
            .facts
            .iter()
            .flat_map(|f| f.tags.iter())
            .filter_map(|t| t.strip_prefix("original:").map(|s| s.to_ascii_lowercase()))
            .collect();
        for e in &ledger.entries {
            let hidden = e.hidden.as_deref().map(str::trim).filter(|h| !h.is_empty());
            let hidden_revealed = revealed.contains(&e.id.to_ascii_lowercase());
            let visibility = if hidden.is_none() || hidden_revealed {
                "player"
            } else {
                "dm"
            };
            let mut body = format!("{}（{}，{}）", e.name, e.id, e.kind);
            if !e.rarity.is_empty() {
                body += &format!("；稀有度 {}", e.rarity);
            }
            if !e.chapter.is_empty() {
                body += &format!("；章节 {}", e.chapter);
            }
            if !e.note.is_empty() {
                body += &format!("；备注 {}", e.note);
            }
            if visibility == "dm" {
                if let Some(h) = hidden {
                    body += &format!("；隐藏面：{h}");
                }
            } else if hidden.is_some() {
                body += "；隐藏面已揭示（见 reveals.yaml）";
            }
            self.add(
                format!("original:{}", e.id),
                "original",
                &e.name,
                format!("{} · {}", save_rel(root, save, original::FILE), e.id),
                body,
                visibility,
                String::new(),
            );
        }
        Ok(())
    }

    fn add_rulings(&mut self) -> Result<()> {
        let root = self.root;
        let save = self.save;
        let edition = edition(root, save)?;
        for (label, local, default) in [
            (
                "common",
                root.join("Rules/rulings.md"),
                root.join("Rules/defaults/rulings.md"),
            ),
            (
                edition.as_str(),
                root.join(format!("Rules/rulings-{edition}.md")),
                root.join(format!("Rules/defaults/rulings-{edition}.md")),
            ),
        ] {
            let path = if local.is_file() {
                local
            } else if default.is_file() {
                default
            } else {
                continue;
            };
            let text = fs::read_to_string(&path)
                .map_err(|e| anyhow!("无法读取 {}：{}", rel(root, &path), e))?;
            for section in adventure::sections(&text) {
                if section.level < 3 {
                    continue;
                }
                let Some(anchor) = section
                    .heading
                    .split_whitespace()
                    .next()
                    .filter(|a| is_ruling_anchor(a))
                else {
                    continue;
                };
                let body = strip_heading(section.text(&text));
                self.add(
                    format!("ruling:{label}:{anchor}"),
                    "ruling",
                    &section.heading,
                    format!("{} · {}", rel(root, &path), anchor),
                    body,
                    "player",
                    String::new(),
                );
            }
        }
        Ok(())
    }

    fn add_srd(&mut self) -> Result<()> {
        let root = self.root;
        let save = self.save;
        let edition = edition(root, save)?;
        let dir = root.join("Rules/combat").join(&edition).join("srd");
        if !dir.is_dir() {
            return Ok(());
        }
        let mut packs: Vec<PathBuf> = fs::read_dir(&dir)
            .map_err(|e| anyhow!("无法读取 {}：{e}", rel(root, &dir)))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name()
                        .is_some_and(|n| n.to_string_lossy().ends_with(".pack.json"))
            })
            .collect();
        packs.sort();
        for path in packs {
            let text = fs::read_to_string(&path)
                .map_err(|e| anyhow!("无法读取 {}：{e}", rel(root, &path)))?;
            let value: serde_json::Value = serde_json::from_str(&text)
                .map_err(|e| anyhow!("{} 损坏：{e}", rel(root, &path)))?;
            self.add_srd_pack(&edition, &value);
        }
        Ok(())
    }

    fn add_srd_pack(&mut self, edition: &str, value: &serde_json::Value) {
        let label = srd_label(edition);
        let mut added = false;
        if let Some(content) = value.get("content").and_then(|c| c.as_object()) {
            for (key, kind) in SRD_KINDS {
                let Some(items) = content.get(key).and_then(|v| v.as_array()) else {
                    continue;
                };
                for item in items {
                    if self.add_srd_item(label, kind, item) {
                        added = true;
                    }
                }
            }
        }
        if added {
            return;
        }
        // A pack with only an index (no content section) still contributes
        // title-level entries.
        if let Some(entries) = value
            .get("index")
            .and_then(|i| i.get("entries"))
            .and_then(|e| e.as_array())
        {
            for item in entries {
                let kind = item.get("kind").and_then(|k| k.as_str()).unwrap_or("entry");
                self.add_srd_item(label, kind, item);
            }
        }
    }

    fn add_srd_item(&mut self, label: &str, kind: &str, item: &serde_json::Value) -> bool {
        let Some(id) = item
            .get("id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
        else {
            return false;
        };
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let section = item.get("section").and_then(|v| v.as_str()).unwrap_or(kind);
        let page = item.get("page").and_then(|v| v.as_u64()).unwrap_or(0);
        let aliases = item
            .get("aliases")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join("、")
            })
            .unwrap_or_default();
        let body = item
            .get("text")
            .and_then(|v| v.as_str())
            .or_else(|| item.get("description").and_then(|v| v.as_str()))
            .or_else(|| item.get("notes").and_then(|v| v.as_str()))
            .unwrap_or("");
        let mut excerpt = body.to_string();
        if !aliases.is_empty() {
            excerpt += &format!("\n别名：{aliases}");
        }
        if excerpt.trim().is_empty() {
            excerpt = format!("{name}（{kind}，{section}）");
        }
        let citation = if page > 0 {
            format!("{label} · {section} p.{page} · {id}")
        } else {
            format!("{label} · {section} · {id}")
        };
        self.add(
            format!("srd:{kind}:{id}"),
            "srd",
            name,
            citation,
            excerpt,
            "player",
            String::new(),
        );
        true
    }

    fn add_books(&mut self) -> Result<()> {
        let root = self.root;
        let save = self.save;
        let edition = edition(root, save)?;
        let category = root.join("Rules").join(&edition);
        for (slug, dir) in library::category_indexes(&category) {
            let Some(idx) = read_structured(root, &dir)? else {
                continue;
            };
            let title = book_title(&idx, &dir, &slug);
            let pages = read_pages(&dir);
            let body_source = pages.as_ref().map(|(_, text, _)| text.as_str());
            let sections = pages.as_ref().map(|(_, _, sections)| sections.as_slice());
            let mut used = BTreeSet::new();
            for (kind, entries) in structured_groups(&idx) {
                for (n, item) in entries.iter().enumerate() {
                    if item.title.trim().is_empty() {
                        continue;
                    }
                    let base = if !item.anchor.is_empty() {
                        item.anchor.clone()
                    } else if item.page > 0 {
                        format!("p{}", item.page)
                    } else {
                        format!("{kind}-{n}")
                    };
                    let anchor = unique_anchor(&base, &mut used);
                    let body = body_for(
                        body_source,
                        sections,
                        &item.title,
                        &format!("{kind}：{}", item.title),
                    );
                    let citation = if item.page > 0 {
                        format!("{} p.{}", title, item.page)
                    } else {
                        format!("{} · {}", title, kind)
                    };
                    self.add(
                        format!("book:{edition}:{slug}:{anchor}"),
                        "book",
                        &item.title,
                        citation,
                        body,
                        "player",
                        String::new(),
                    );
                }
            }
        }
        Ok(())
    }

    fn add_adventure(&mut self) -> Result<()> {
        let root = self.root;
        let save = self.save;
        let Some(slug) = start::adventure_slug(save) else {
            return Ok(());
        };
        let dirs = library::adventure_indexes(root, &slug);
        let multi = dirs.len() > 1;
        let has_track = adventure::current_track_index(save).is_some();
        for dir in dirs {
            let Some(idx) = read_structured(root, &dir)? else {
                continue;
            };
            let title = book_title(&idx, &dir, &slug);
            let pages = read_pages(&dir);
            let body_source = pages.as_ref().map(|(_, text, _)| text.as_str());
            let sections = pages.as_ref().map(|(_, _, sections)| sections.as_slice());
            let part = if multi {
                format!("{}-", library::slug(&library::index_stem(&dir)))
            } else {
                String::new()
            };
            let mut used = BTreeSet::new();
            for (kind, entries) in structured_groups(&idx) {
                for (n, item) in entries.iter().enumerate() {
                    if item.title.trim().is_empty() {
                        continue;
                    }
                    let base = if !item.anchor.is_empty() {
                        item.anchor.clone()
                    } else if item.page > 0 {
                        format!("p{}", item.page)
                    } else {
                        format!("{kind}-{n}")
                    };
                    let anchor = format!("{part}{}", unique_anchor(&base, &mut used));
                    let section = sections.and_then(|s| find_section(s, &item.title));
                    let hidden = if let Some(s) = section {
                        adventure::dm_only(s)
                            || adventure::ahead_of_progress(save, s).is_some()
                            || future_without_track(has_track, s)
                    } else {
                        // A structured index without the matching body still
                        // respects DM-only / chapter markers in the title.
                        let pseudo = adventure::Section {
                            level: 0,
                            heading: item.title.clone(),
                            start: 0,
                            end: 0,
                            start_byte: 0,
                            end_byte: 0,
                            path: vec![item.title.clone()],
                        };
                        adventure::dm_only(&pseudo)
                            || adventure::ahead_of_progress(save, &pseudo).is_some()
                            || future_without_track(has_track, &pseudo)
                    };
                    let visibility = if hidden { "dm" } else { "player" };
                    let body = body_for(
                        body_source,
                        sections,
                        &item.title,
                        &format!("{kind}：{}", item.title),
                    );
                    let citation = section
                        .and_then(|s| {
                            pages.as_ref().map(|(path, _, _)| {
                                format!(
                                    "{} · {}（{}#p{}）",
                                    title,
                                    s.path.join(" / "),
                                    rel(root, path),
                                    item.page
                                )
                            })
                        })
                        .unwrap_or_else(|| format!("{} · {}（#{}）", title, item.title, anchor));
                    self.add(
                        format!("adventure:{slug}:{anchor}"),
                        "adventure",
                        &item.title,
                        citation,
                        body,
                        visibility,
                        format!("{slug}|{}|{}", library::index_stem(&dir), item.page),
                    );
                }
            }

            let registry = handout::load_effective(root, &dir).map_err(|e| {
                anyhow!(
                    "无法读取 {}：{}",
                    rel(root, &dir.join(handout::REGISTRY)),
                    sanitize(root, save, &e.to_string())
                )
            })?;
            for h in &registry.entries {
                let visibility = if h.player() { "player" } else { "dm" };
                let mut title = h.caption.clone();
                if title.is_empty() {
                    title = if h.area.is_empty() {
                        format!("p.{} {}", h.page, h.kind)
                    } else {
                        format!("{}（p.{}）", h.area, h.page)
                    };
                }
                let body = format!(
                    "资料图 {}：{}；类型 {}；页码 {}；区域 {}",
                    h.id, title, h.kind, h.page, h.area
                );
                let anchor = format!("{part}handout-{}", h.id);
                self.add(
                    format!("adventure:{slug}:{anchor}"),
                    "adventure",
                    &title,
                    format!(
                        "{} · 资料图 {}（{}，p.{}）",
                        title,
                        h.id,
                        rel(root, &dir),
                        h.page
                    ),
                    body,
                    visibility,
                    format!("{slug}|{}|{}", library::index_stem(&dir), h.page),
                );
            }
        }
        Ok(())
    }

    fn apply_secret_filter(&mut self, terms: &[secret::Term]) -> Result<()> {
        if terms.is_empty() {
            return Ok(());
        }
        for r in self.map.values_mut() {
            let matching: Vec<&secret::Term> = terms
                .iter()
                .filter(|t| contains_term(&r.secret_text, &t.term.to_lowercase()))
                .collect();
            if matching.is_empty() {
                continue;
            }
            // A structurally DM-only entry may keep its own secret term in the
            // DM view (a future chapter's heading, an original's hidden face).
            // Any cross-entry match still blocks the entry, even with
            // --include-hidden.
            if r.entry.visibility == "dm" && matching.iter().all(|t| intrinsic_secret(&r.entry, t))
            {
                continue;
            }
            r.blocked = true;
            r.entry.visibility = "dm".into();
            r.entry.known = false;
        }
        Ok(())
    }
}

fn intrinsic_secret(entry: &Entry, term: &secret::Term) -> bool {
    if entry.authority == "original" {
        if let Some(id) = entry.id.strip_prefix("original:") {
            return term.source.starts_with("原创 ") && term.source.contains(id);
        }
    }
    if entry.authority == "adventure" {
        if let Some(heading) = term.source.strip_prefix("冒险书：") {
            return adventure::normalize_for_search(heading)
                == adventure::normalize_for_search(&entry.title);
        }
    }
    false
}
