use super::*;

pub(super) fn show_diff(
    cli: &Cli,
    selected: Option<&str>,
    from: Option<&std::path::Path>,
    format: DiffFormat,
) -> Result<()> {
    let (root, manifest, current_lock) = read_snapshot(cli)?;
    let names: Vec<String> = match selected {
        None | Some("all") => manifest.targets.keys().cloned().collect(),
        Some(name) => {
            manifest.target(name).with_context(|| {
                let available = manifest
                    .targets
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("available targets: {available}")
            })?;
            vec![name.to_owned()]
        }
    };
    if let Some(from_path) = from {
        let old_text = std::fs::read_to_string(from_path)
            .with_context(|| format!("cannot read lockfile {}", from_path.display()))?;
        let old_lock: Lockfile = toml::from_str(&old_text)
            .with_context(|| format!("invalid lockfile {}", from_path.display()))?;
        old_lock.validate()?;
        let mut all_targets: std::collections::BTreeSet<String> = names.iter().cloned().collect();
        if selected.is_none() || selected == Some("all") {
            all_targets.extend(
                current_lock
                    .targets
                    .keys()
                    .chain(current_lock.runtimes.keys())
                    .cloned(),
            );
            all_targets.extend(old_lock.targets.keys().cloned());
            all_targets.extend(old_lock.runtimes.keys().cloned());
        }
        let mut report = Vec::new();
        let mut lines = Vec::new();
        if matches!(format, DiffFormat::Markdown) {
            lines.push("### Enderpin lock diff".into());
            lines.push(String::new());
        }
        let mut any_change = false;
        for name in &all_targets {
            let old_rt = old_lock.runtimes.get(name);
            let new_rt = current_lock.runtimes.get(name);
            let mut rt_changes = Vec::new();
            let rt_label = |r: &enderpin::runtime::RuntimeLock| {
                format!(
                    "MC {} / {} {} (Java {})",
                    clean(&r.minecraft),
                    clean(&r.loader),
                    clean(&r.loader_version),
                    clean(&r.java.release)
                )
            };
            match (old_rt, new_rt) {
                (Some(a), Some(b)) if serde_json::to_vec(a)? != serde_json::to_vec(b)? => {
                    let mut to = rt_label(b);
                    if rt_label(a) == to {
                        to.push_str(" (runtime lock changed)");
                    }
                    rt_changes
                        .push(serde_json::json!({"action":"updated","from":rt_label(a),"to":to}));
                }
                (None, Some(b)) => {
                    rt_changes.push(serde_json::json!({
                        "action": "added",
                        "to": rt_label(b),
                    }));
                }
                (Some(a), None) => {
                    rt_changes.push(serde_json::json!({
                        "action": "removed",
                        "from": rt_label(a),
                    }));
                }
                _ => {}
            }
            let old_target = old_lock.targets.get(name);
            let new_target = current_lock.targets.get(name);
            let old_pkgs: BTreeMap<_, _> = old_target
                .into_iter()
                .flat_map(|t| &t.packages)
                .map(|p| (&p.key, p))
                .collect();
            let new_pkgs: BTreeMap<_, _> = new_target
                .into_iter()
                .flat_map(|t| &t.packages)
                .map(|p| (&p.key, p))
                .collect();
            let version = |p: &enderpin::model::LockedPackage| {
                p.version_number
                    .as_deref()
                    .or(p.version.as_deref())
                    .unwrap_or("URL")
                    .to_owned()
            };
            let mut pkg_changes = Vec::new();
            for (key, p) in &new_pkgs {
                match old_pkgs.get(key) {
                    None => pkg_changes
                        .push(serde_json::json!({"action":"added","name":p.name,"to":version(p)})),
                    Some(old) if serde_json::to_vec(old)? != serde_json::to_vec(p)? => {
                        let mut from = version(old);
                        let mut to = version(p);
                        if old.sha512 != p.sha512 {
                            from.push_str(&format!(" (SHA512 {}…)", &old.sha512[..12]));
                            to.push_str(&format!(" (SHA512 {}… changed)", &p.sha512[..12]));
                        } else if from == to {
                            to.push_str(" (metadata changed)");
                        }
                        pkg_changes.push(serde_json::json!({"action":"updated","name":p.name,"from":from,"to":to,"old_sha512":old.sha512,"sha512":p.sha512}));
                    }
                    _ => {}
                }
            }
            for (key, p) in &old_pkgs {
                if !new_pkgs.contains_key(key) {
                    pkg_changes.push(
                        serde_json::json!({"action":"removed","name":p.name,"from":version(p)}),
                    );
                }
            }
            let metadata_changed = pkg_changes.is_empty()
                && serde_json::to_vec(&old_target)? != serde_json::to_vec(&new_target)?;
            if rt_changes.is_empty() && pkg_changes.is_empty() && !metadata_changed {
                continue;
            }
            if metadata_changed {
                lines.push(format!("- {} package lock metadata changed", clean(name)));
            }
            any_change = true;
            match format {
                DiffFormat::Markdown => {
                    lines.push(format!("#### `{}`", clean(name)));
                    for rc in &rt_changes {
                        match rc["action"].as_str().unwrap_or("") {
                            "updated" => lines.push(format!(
                                "- Runtime: `{}` → `{}`",
                                rc["from"].as_str().unwrap_or(""),
                                rc["to"].as_str().unwrap_or("")
                            )),
                            "added" => lines.push(format!(
                                "- Runtime added: `{}`",
                                rc["to"].as_str().unwrap_or("")
                            )),
                            "removed" => lines.push(format!(
                                "- Runtime removed: `{}`",
                                rc["from"].as_str().unwrap_or("")
                            )),
                            _ => {}
                        }
                    }
                    if !pkg_changes.is_empty() {
                        lines.push(String::new());
                        lines.push("| Change | Package | Version |".into());
                        lines.push("| --- | --- | --- |".into());
                        for pc in &pkg_changes {
                            let pkg = clean(pc["name"].as_str().unwrap_or(""));
                            match pc["action"].as_str().unwrap_or("") {
                                "added" => lines.push(format!(
                                    "| Added | `{pkg}` | `{}` |",
                                    clean(pc["to"].as_str().unwrap_or(""))
                                )),
                                "removed" => lines.push(format!(
                                    "| Removed | `{pkg}` | `{}` |",
                                    clean(pc["from"].as_str().unwrap_or(""))
                                )),
                                "updated" => lines.push(format!(
                                    "| Updated | `{pkg}` | `{}` → `{}` |",
                                    clean(pc["from"].as_str().unwrap_or("")),
                                    clean(pc["to"].as_str().unwrap_or(""))
                                )),
                                _ => {}
                            }
                        }
                    }
                    lines.push(String::new());
                }
                DiffFormat::Text => {
                    lines.push(clean(name));
                    for rc in &rt_changes {
                        match rc["action"].as_str().unwrap_or("") {
                            "updated" => lines.push(format!(
                                "  ~ runtime: {} -> {}",
                                rc["from"].as_str().unwrap_or(""),
                                rc["to"].as_str().unwrap_or("")
                            )),
                            "added" => lines
                                .push(format!("  + runtime: {}", rc["to"].as_str().unwrap_or(""))),
                            "removed" => lines.push(format!(
                                "  - runtime: {}",
                                rc["from"].as_str().unwrap_or("")
                            )),
                            _ => {}
                        }
                    }
                    for pc in &pkg_changes {
                        let pkg = clean(pc["name"].as_str().unwrap_or(""));
                        match pc["action"].as_str().unwrap_or("") {
                            "added" => lines.push(format!(
                                "  + {pkg} {}",
                                clean(pc["to"].as_str().unwrap_or(""))
                            )),
                            "removed" => lines.push(format!(
                                "  - {pkg} {}",
                                clean(pc["from"].as_str().unwrap_or(""))
                            )),
                            "updated" => lines.push(format!(
                                "  ~ {pkg} {} -> {}",
                                clean(pc["from"].as_str().unwrap_or("")),
                                clean(pc["to"].as_str().unwrap_or(""))
                            )),
                            _ => {}
                        }
                    }
                }
            }
            report.push(serde_json::json!({
                "target": name,
                "package_metadata_changed": metadata_changed,
                "runtime_changes": rt_changes,
                "package_changes": pkg_changes,
            }));
        }
        if !any_change {
            lines.push(match format {
                DiffFormat::Markdown => "No lock changes.".into(),
                DiffFormat::Text => "No lock changes.".into(),
            });
        }
        return cli.emit(
            &serde_json::json!({"mode": "lock", "targets": report}),
            lines.join("\n"),
        );
    }
    // Compare managed files/ (including file_groups) against run/ without printing file contents.
    let mut report = Vec::new();
    let mut lines = Vec::new();
    if matches!(format, DiffFormat::Markdown) {
        lines.push("### Enderpin managed file diff".into());
        lines.push(String::new());
    }
    let mut any_change = false;
    for name in &names {
        let target = manifest.target(name)?;
        let inputs = enderpin::workspace::shared_file_inputs(&root, name, &target.file_groups)?;
        let mut modified = Vec::new();
        let mut missing_in_run = Vec::new();
        let mut unchanged = 0usize;
        for (dest, src) in &inputs {
            let src_path = enderpin::storage::safe_path(&root, src)?;
            let dest_path = enderpin::storage::safe_path(&root, dest)?;
            if !dest_path.try_exists()? {
                missing_in_run.push(serde_json::json!({"source": src, "destination": dest}));
                continue;
            }
            let src_hash = enderpin::storage::hash_file(&src_path)?.0;
            let dest_hash = enderpin::storage::hash_file(&dest_path)?.0;
            if src_hash == dest_hash {
                unchanged += 1;
            } else {
                modified.push(serde_json::json!({"source": src, "destination": dest}));
            }
        }
        let removals = enderpin::workspace::pending_removals(&root, name, &inputs)?;
        for (path, conflict) in &removals {
            any_change = true;
            let label = if *conflict {
                "Removal blocked by local edit"
            } else {
                "Pending removal"
            };
            lines.push(format!("- {label}: {}", clean(path)));
        }
        if !modified.is_empty() || !missing_in_run.is_empty() {
            any_change = true;
            match format {
                DiffFormat::Markdown => {
                    lines.push(format!("#### `{}`", clean(name)));
                    for item in &modified {
                        lines.push(format!(
                            "- Modified: `{}` ≠ `{}`",
                            clean(item["source"].as_str().unwrap_or("")),
                            clean(item["destination"].as_str().unwrap_or(""))
                        ));
                    }
                    for item in &missing_in_run {
                        lines.push(format!(
                            "- Missing in run: `{}` → `{}`",
                            clean(item["source"].as_str().unwrap_or("")),
                            clean(item["destination"].as_str().unwrap_or(""))
                        ));
                    }
                    lines.push(String::new());
                }
                DiffFormat::Text => {
                    lines.push(clean(name));
                    for item in &modified {
                        lines.push(format!(
                            "  ~ {} != {}",
                            clean(item["source"].as_str().unwrap_or("")),
                            clean(item["destination"].as_str().unwrap_or(""))
                        ));
                    }
                    for item in &missing_in_run {
                        lines.push(format!(
                            "  + {} (not yet in {})",
                            clean(item["source"].as_str().unwrap_or("")),
                            clean(item["destination"].as_str().unwrap_or(""))
                        ));
                    }
                }
            }
        }
        report.push(serde_json::json!({
            "target": name,
            "removals": removals,
            "modified": modified,
            "missing_in_run": missing_in_run,
            "unchanged": unchanged,
        }));
    }
    if !any_change {
        lines.push("All managed files match run/.".into());
    }
    cli.emit(
        &serde_json::json!({"mode": "files", "targets": report}),
        lines.join("\n"),
    )
}
