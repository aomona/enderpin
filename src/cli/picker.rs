//! Shared Modrinth browser. Selections live outside the current result page.
use super::*;
use console::{Key, Term, style, truncate_str};
use enderpin::registry::{Modrinth, SearchFilters, SearchHit, SearchResults};

pub(super) struct Browser<'a> {
    pub minecraft: &'a str,
    pub loader: &'a str,
    pub kind: Kind,
    pub target: &'a str,
    pub sides: Vec<Side>,
    pub existing: &'a BTreeMap<String, Package>,
}

pub(super) struct Choice {
    pub hit: SearchHit,
    pub pin: Option<String>,
}

#[derive(Default)]
struct SelectionState {
    picked: BTreeMap<String, SearchHit>,
    pins: BTreeMap<String, (String, String)>,
    cursor: usize,
    review: bool,
}

impl SelectionState {
    fn toggle(&mut self, hit: &SearchHit) {
        if self.picked.remove(&hit.project_id).is_none() {
            self.picked.insert(hit.project_id.clone(), hit.clone());
        } else {
            self.pins.remove(&hit.project_id);
        }
        if self.review {
            self.cursor = self.cursor.min(self.picked.len().saturating_sub(1));
        }
    }
}

pub(super) fn prompt() -> Result<String> {
    Ok(Input::<String>::new()
        .with_prompt("Search Modrinth mods (empty: skip)")
        .allow_empty(true)
        .validate_with(|q: &String| {
            if q.len() <= 400 {
                Ok(())
            } else {
                Err("Use at most 400 bytes")
            }
        })
        .interact_text()?)
}

fn downloads(n: u64) -> String {
    match n {
        1_000_000.. => format!("{:.1}M", n as f64 / 1_000_000.0),
        1_000.. => format!("{:.1}k", n as f64 / 1_000.0),
        _ => n.to_string(),
    }
}

impl Browser<'_> {
    fn declared(&self, hit: &SearchHit) -> bool {
        self.existing.contains_key(&hit.slug)
            || self.existing.values().any(|p| {
                p.modrinth
                    .as_deref()
                    .is_some_and(|id| id == hit.project_id || id == hit.slug)
            })
    }

    fn details(
        &self,
        registry: &mut Modrinth,
        hit: &SearchHit,
        state: &SelectionState,
    ) -> Result<()> {
        let project = registry.project(&hit.project_id)?;
        let pin = state.pins.get(&hit.project_id);
        let version = registry
            .compatible_versions(&project.id, self.minecraft, self.loader, self.kind)?
            .into_iter()
            .find(|v| {
                pin.map_or(v.version_type == "release", |p| v.id == p.0)
                    && self
                        .sides
                        .iter()
                        .any(|&side| v.default_enabled(&project, side, self.kind))
            })
            .context("No compatible release. Try V for other builds.")?;
        let file = version.file(self.kind, None)?;
        let ids: Vec<_> = version
            .dependencies
            .iter()
            .filter_map(|d| d.project_id.clone())
            .collect();
        registry.prefetch_projects(&ids)?;
        let mut rows = vec![
            format!(
                "{}  ·  {}  ·  {}",
                project.title, version.version_number, version.version_type
            ),
            format!(
                "{}   {:.1} MiB   {}",
                file.filename,
                file.size as f64 / 1048576.0,
                version.date_published.get(..10).unwrap_or("?")
            ),
            format!(
                "https://modrinth.com/{}/{}/version/{}",
                self.kind.api_type(),
                project.slug,
                version.id
            ),
            project.description,
            String::new(),
            format!("Dependencies ({})", version.dependencies.len()),
        ];
        for dep in &version.dependencies {
            let name = match &dep.project_id {
                Some(id) => registry.project(id)?.title,
                None => dep
                    .version_id
                    .clone()
                    .unwrap_or_else(|| "External file".into()),
            };
            rows.push(format!("  {}  ·  {}", dep.dependency_type, name));
        }
        rows.push(String::new());
        rows.push("Changelog".into());
        rows.extend(
            version
                .changelog
                .as_deref()
                .unwrap_or("No release notes")
                .lines()
                .map(str::to_owned),
        );
        let term = Term::stderr();
        let (height, width) = term.size();
        let width = usize::from(width).saturating_sub(2).max(4);
        let visible = usize::from(height).saturating_sub(3).max(1);
        let mut lines = Vec::new();
        for row in rows.into_iter().take(2000) {
            let text = clean(&row.chars().take(4096).collect::<String>());
            let mut rest = text.as_str();
            while console::measure_text_width(rest) > width {
                let part = truncate_str(rest, width, "");
                if part.is_empty() {
                    break;
                }
                lines.push(part.to_string());
                rest = &rest[part.len()..];
            }
            lines.push(rest.to_owned());
        }
        let mut start: usize = 0;
        loop {
            let end = (start + visible).min(lines.len());
            for line in &lines[start..end] {
                term.write_line(line)?;
            }
            term.write_line(&truncate_str(
                &format!("↑↓ Scroll   Esc Back   {end}/{}", lines.len()),
                width,
                "…",
            ))?;
            let key = term.read_key()?;
            term.clear_last_lines(end - start + 1)?;
            let last = lines.len().saturating_sub(visible);
            start = match key {
                Key::ArrowDown | Key::Char('j') => (start + 1).min(last),
                Key::ArrowUp | Key::Char('k') => start.saturating_sub(1),
                Key::PageDown | Key::Char(' ') => (start + visible).min(last),
                Key::PageUp => start.saturating_sub(visible),
                Key::Home => 0,
                Key::End => last,
                _ => break,
            };
        }
        Ok(())
    }

    fn choose_version(
        &self,
        registry: &mut Modrinth,
        hit: &SearchHit,
        state: &mut SelectionState,
    ) -> Result<()> {
        let project = registry.project(&hit.project_id)?;
        let versions: Vec<_> = registry
            .compatible_versions(&project.id, self.minecraft, self.loader, self.kind)?
            .into_iter()
            .filter(|v| {
                v.compatible(self.minecraft, self.loader, self.kind)
                    && self
                        .sides
                        .iter()
                        .any(|&side| v.default_enabled(&project, side, self.kind))
                    && v.file(self.kind, None).is_ok()
            })
            .collect();
        ensure!(
            !versions.is_empty(),
            "No compatible builds for {}",
            hit.slug
        );
        let mut labels = vec!["Auto • latest compatible release".to_owned()];
        for v in &versions {
            let count = v
                .dependencies
                .iter()
                .filter(|d| d.dependency_type == "required")
                .count();
            let file = v.file(self.kind, None)?;
            labels.push(format!(
                "{}  {}  {}  {:.1} MiB  {} required",
                clean(&v.version_number),
                clean(&v.version_type),
                clean(v.date_published.get(..10).unwrap_or("")),
                file.size as f64 / 1048576.0,
                count
            ));
        }
        if let Some(index) = FuzzySelect::new()
            .with_prompt(format!(
                "{} • choose a build to add (Esc: back)",
                clean(&hit.title)
            ))
            .items(&labels)
            .default(
                state
                    .pins
                    .get(&hit.project_id)
                    .and_then(|p| versions.iter().position(|v| v.id == p.0))
                    .map_or(0, |i| i + 1),
            )
            .max_length(10)
            .interact_opt()?
        {
            state.picked.insert(hit.project_id.clone(), hit.clone());
            if index == 0 {
                state.pins.remove(&hit.project_id);
            } else {
                let v = &versions[index - 1];
                state.pins.insert(
                    hit.project_id.clone(),
                    (
                        v.id.clone(),
                        format!("{} {}", clean(&v.version_number), clean(&v.version_type)),
                    ),
                );
            }
        }
        Ok(())
    }

    pub fn pick(
        &self,
        registry: &mut Modrinth,
        mut query: String,
        mut page: SearchResults,
        initial: Vec<SearchHit>,
    ) -> Result<Option<Vec<Choice>>> {
        let term = Term::stderr();
        let mut state = SelectionState::default();
        for hit in initial {
            state.toggle(&hit);
        }
        let mut filters = SearchFilters::default();
        let mut categories = vec![];
        let mut saved_cursor = 0;
        let mut notice = String::new();
        loop {
            let hits: Vec<_> = if state.review {
                state.picked.values().cloned().collect()
            } else {
                page.hits.clone()
            };
            let (height, width) = term.size();
            let width = usize::from(width).saturating_sub(2).max(1);
            let visible = usize::from(height).saturating_sub(12).clamp(1, 14);
            let start = state
                .cursor
                .saturating_sub(visible / 2)
                .min(hits.len().saturating_sub(visible));
            let next = page.offset.saturating_add(page.hits.len() as u64);
            let heading = if state.review {
                "Selected projects".to_owned()
            } else {
                format!(
                    "{}–{} / {}   {}",
                    if page.hits.is_empty() {
                        0
                    } else {
                        page.offset.saturating_add(1)
                    },
                    next,
                    page.total_hits,
                    clean(&query)
                )
            };
            let mut lines = vec![
                format!(
                    "{}   {} · {} · {} · {:?}",
                    style(format!("{} selected", state.picked.len()))
                        .green()
                        .bold(),
                    self.target,
                    self.minecraft,
                    self.loader,
                    self.kind
                ),
                format!(
                    "{} · {} · {}",
                    filters.index.as_deref().unwrap_or("relevance"),
                    filters.category.as_deref().unwrap_or("all categories"),
                    heading
                ),
            ];
            if hits.is_empty() {
                lines.push(
                    if state.review {
                        "No selections. Tab to return."
                    } else {
                        "No results. Press / to search again."
                    }
                    .into(),
                );
            }
            for (i, hit) in hits.iter().enumerate().skip(start).take(visible) {
                let mark = if self.declared(hit) {
                    "[added]"
                } else if state.picked.contains_key(&hit.project_id) {
                    "[x]"
                } else {
                    "[ ]"
                };
                let row = format!(
                    "{} {} {}  ·  {}",
                    if i == state.cursor { ">" } else { " " },
                    mark,
                    clean(&hit.title),
                    state
                        .pins
                        .get(&hit.project_id)
                        .map(|p| p.1.clone())
                        .unwrap_or_else(|| clean(&hit.slug))
                );
                lines.push(if i == state.cursor {
                    style(row).cyan().bold().to_string()
                } else {
                    row
                });
            }
            if let Some(hit) = hits.get(state.cursor) {
                let info = &hit.info;
                if !info.author.is_empty() {
                    lines.push(clean(&format!(
                        "by {} · {} downloads · {} follows · updated {} · {}",
                        info.author,
                        downloads(hit.downloads),
                        downloads(info.follows),
                        info.date_modified.get(..10).unwrap_or("?"),
                        info.license
                    )));
                    lines.push(clean(&format!(
                        "Client {} · Server {} · {}",
                        info.client_side,
                        info.server_side,
                        info.display_categories.join(", ")
                    )));
                }
                lines.push(clean(&hit.description));
            }
            if !notice.is_empty() {
                lines.push(std::mem::take(&mut notice));
            }
            lines.push("↑↓ Move   Space Toggle   Tab Selected   / Search".into());
            lines.push("←→ Page   S Sort   C Category   V Versions   D Details".into());
            lines.push(
                if state.picked.is_empty() && !state.review {
                    "Enter Choose highlighted   Esc Cancel"
                } else {
                    "Enter Continue   Esc Cancel"
                }
                .into(),
            );
            for line in &lines {
                term.write_line(&truncate_str(line, width, "…"))?;
            }
            let key = term.read_key()?;
            term.clear_last_lines(lines.len())?;
            let last = hits.len().saturating_sub(1);
            match key {
                Key::Escape | Key::CtrlC => return Ok(None),
                Key::ArrowUp | Key::Char('k') => state.cursor = state.cursor.saturating_sub(1),
                Key::ArrowDown | Key::Char('j') => state.cursor = (state.cursor + 1).min(last),
                Key::Home => state.cursor = 0,
                Key::End => state.cursor = last,
                Key::Tab => {
                    std::mem::swap(&mut saved_cursor, &mut state.cursor);
                    state.review = !state.review;
                    if state.review {
                        state.cursor = 0;
                    }
                }
                Key::Char(' ') => {
                    if let Some(hit) = hits.get(state.cursor) {
                        if self.declared(hit) {
                            notice =
                                "Already configured. Use update or remove to change it.".into();
                        } else {
                            state.toggle(hit);
                        }
                    }
                }
                Key::Enter => {
                    if state.picked.is_empty()
                        && !state.review
                        && let Some(hit) = hits.get(state.cursor)
                    {
                        if self.declared(hit) {
                            notice = "Already configured. Choose another project.".into();
                            continue;
                        }
                        state.toggle(hit);
                    }
                    let ids = state.picked.keys().cloned().collect::<Vec<_>>();
                    if ids.len() > 1
                        && let Err(error) = registry.prefetch_projects(&ids)
                    {
                        eprintln!(
                            "Bulk lookup unavailable, checking individually: {}",
                            clean(&error.to_string())
                        );
                    }
                    return Ok(Some(
                        state
                            .picked
                            .into_values()
                            .map(|hit| Choice {
                                pin: state.pins.remove(&hit.project_id).map(|p| p.0),
                                hit,
                            })
                            .collect(),
                    ));
                }
                Key::Char('d' | 'D') => {
                    if let Some(hit) = hits.get(state.cursor)
                        && let Err(err) = self.details(registry, hit, &state)
                    {
                        notice = clean(&err.to_string());
                    }
                }
                Key::Char('v' | 'V') => {
                    if let Some(hit) = hits.get(state.cursor) {
                        if self.declared(hit) {
                            notice = "Already configured".into();
                            continue;
                        }
                        if let Err(err) = self.choose_version(registry, hit, &mut state) {
                            notice = clean(&err.to_string());
                        }
                    }
                }
                Key::ArrowLeft
                | Key::ArrowRight
                | Key::PageUp
                | Key::PageDown
                | Key::Char('/' | 's' | 'S' | 'c' | 'C') => {
                    let mut next_filters = filters.clone();
                    let (new_query, offset) = match key {
                        Key::Char('s' | 'S') => {
                            let options =
                                ["relevance", "downloads", "follows", "newest", "updated"];
                            let Some(i) = Select::new()
                                .with_prompt("Sort by")
                                .items(options)
                                .default(
                                    options
                                        .iter()
                                        .position(|s| Some(*s) == filters.index.as_deref())
                                        .unwrap_or(0),
                                )
                                .interact_opt()?
                            else {
                                continue;
                            };
                            next_filters.index = Some(options[i].into());
                            (query.clone(), 0)
                        }
                        Key::Char('c' | 'C') => {
                            if categories.is_empty() {
                                match registry.categories(self.kind) {
                                    Ok(tags) => {
                                        categories.push("All categories".to_owned());
                                        categories.extend(tags);
                                    }
                                    Err(err) => {
                                        notice = clean(&err.to_string());
                                        continue;
                                    }
                                }
                            }
                            let Some(i) = FuzzySelect::new()
                                .with_prompt("Category")
                                .items(&categories)
                                .max_length(10)
                                .interact_opt()?
                            else {
                                continue;
                            };
                            next_filters.category = (i > 0).then(|| categories[i].clone());
                            (query.clone(), 0)
                        }
                        Key::Char('/') => {
                            let q = Input::<String>::new()
                                .with_prompt("Search (empty: back)")
                                .allow_empty(true)
                                .interact_text()?;
                            if q.trim().is_empty() {
                                continue;
                            }
                            (q, 0)
                        }
                        _ if state.review => continue,
                        Key::ArrowLeft | Key::PageUp if page.offset > 0 => (
                            query.clone(),
                            page.offset.saturating_sub(enderpin::registry::SEARCH_LIMIT),
                        ),
                        Key::ArrowRight | Key::PageDown
                            if next < page.total_hits && !hits.is_empty() =>
                        {
                            (query.clone(), next)
                        }
                        _ => continue,
                    };
                    term.write_line("Searching Modrinth…")?;
                    let result = registry.search_filtered(
                        &new_query,
                        self.minecraft,
                        self.loader,
                        self.kind,
                        offset,
                        &next_filters,
                    );
                    term.clear_last_lines(1)?;
                    match result {
                        Ok(results) => {
                            filters = next_filters;
                            page = results;
                            query = new_query;
                            state.cursor = 0;
                            state.review = false;
                        }
                        Err(e) => notice = clean(&format!("Search failed: {e}")),
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_removal_forgets_pin_and_keeps_cursor_in_range() -> Result<()> {
        let mut state = SelectionState::default();
        let mut hit: SearchHit = serde_json::from_value(serde_json::json!({
            "project_id":"A","slug":"a","title":"A","description":"","project_type":"mod","downloads":1,
            "author":"test","display_categories":["optimization"]
        }))?;
        assert_eq!(hit.info.author, "test");
        state.toggle(&hit);
        hit.project_id = "B".into();
        state.toggle(&hit);
        state.pins.insert("B".into(), ("id".into(), "1.0".into()));
        state.review = true;
        state.cursor = 1;
        state.toggle(&hit);
        assert_eq!(state.cursor, 0);
        assert!(state.pins.is_empty());
        assert_eq!(state.picked.len(), 1);
        assert!(state.picked.contains_key("A"));
        Ok(())
    }
}
