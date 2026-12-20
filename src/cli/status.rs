use super::*;

pub(super) fn show_status(cli: &Cli, selected: Option<&str>) -> Result<()> {
    let (root, manifest, lockfile) = read_snapshot(cli)?;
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
    let mut entries = Vec::new();
    let mut hints = Vec::new();
    for name in &names {
        let target = manifest.target(name)?;
        let entry = manifest.targets.get(name);
        let runtime_fp = enderpin::runtime::RuntimeLock::fingerprint(&manifest, name)?;
        let package_fp = target.fingerprint()?;
        let runtime_status = match lockfile.runtimes.get(name) {
            None => "missing",
            Some(lock) if lock.fingerprint == runtime_fp => "current",
            Some(_) => "stale",
        };
        let (package_status, package_count) = match lockfile.targets.get(name) {
            None => ("missing", 0usize),
            Some(lock) if lock.fingerprint == package_fp => ("current", lock.packages.len()),
            Some(lock) => ("stale", lock.packages.len()),
        };
        let run_exists =
            enderpin::storage::safe_path(&root, &enderpin::model::game_directory(name))?
                .try_exists()?;
        use enderpin::sandbox::permissions::{Local, inspect};
        let approval = match Local::read(&root, name) {
            Err(_) => "invalid",
            Ok(mut local) => match local.approved.take() {
                None => "pending",
                Some(saved) if enderpin::model::validate_hash(&saved).is_err() => "invalid",
                Some(_) if runtime_status != "current" || package_status != "current" => "unknown",
                Some(saved) => match inspect(&root, &manifest, &lockfile, name, local)
                    .and_then(|plan| plan.fingerprint())
                {
                    Ok(fp) if fp == saved => "approved",
                    Ok(_) => "stale",
                    Err(_) => "unknown",
                },
            },
        };
        if runtime_status != "current" || package_status != "current" {
            hints.push(format!("enderpin sync --target {name}"));
        } else if approval != "approved" {
            hints.push(format!("enderpin permissions show --target {name}"));
        }
        let kind_label = match target.kind {
            enderpin::model::TargetType::Client => "client",
            enderpin::model::TargetType::Server => "server",
            enderpin::model::TargetType::Proxy => "proxy",
        };
        entries.push(serde_json::json!({
            "target": name,
            "type": kind_label,
            "minecraft": target.minecraft,
            "loader": target.loader,
            "loader_version": target.loader_version,
            "memory_mib": target.memory_mib,
            "profile": entry.and_then(|e| e.profile.as_deref()),
            "groups": target.groups,
            "file_groups": target.file_groups,
            "runtime_lock": runtime_status,
            "package_lock": package_status,
            "packages": package_count,
            "approval": approval,
            "run_dir_exists": run_exists,
        }));
    }
    if cli.json() {
        return cli.emit(
            &serde_json::json!({
                "workspace": root,
                "minecraft": manifest.minecraft,
                "targets": entries,
                "next": hints,
            }),
            "",
        );
    }
    let mut lines = vec![format!(
        "Workspace: {} (default Minecraft {})",
        clean(&root.display().to_string()),
        clean(&manifest.minecraft)
    )];
    for item in &entries {
        let loader = match item["loader_version"].as_str() {
            Some(v) => format!("{} {}", item["loader"].as_str().unwrap_or(""), clean(v)),
            None => item["loader"].as_str().unwrap_or("").to_owned(),
        };
        let mut extras = Vec::new();
        if let Some(profile) = item["profile"].as_str() {
            extras.push(format!("profile={}", clean(profile)));
        }
        if let Some(groups) = item["groups"].as_array().filter(|g| !g.is_empty()) {
            let names: Vec<_> = groups
                .iter()
                .filter_map(|v| v.as_str())
                .map(clean)
                .collect();
            extras.push(format!("groups={}", names.join(",")));
        }
        if let Some(fg) = item["file_groups"].as_array().filter(|g| !g.is_empty()) {
            let names: Vec<_> = fg.iter().filter_map(|v| v.as_str()).map(clean).collect();
            extras.push(format!("file_groups={}", names.join(",")));
        }
        let extra_str = if extras.is_empty() {
            String::new()
        } else {
            format!(" [{}]", extras.join(" "))
        };
        lines.push(format!(
            "  {} ({}) — MC {} / {} / {} MiB{}",
            clean(item["target"].as_str().unwrap_or("")),
            item["type"].as_str().unwrap_or(""),
            clean(item["minecraft"].as_str().unwrap_or("")),
            loader,
            item["memory_mib"].as_u64().unwrap_or(2048),
            extra_str,
        ));
        lines.push(format!(
            "    runtime={}  packages={} ({})  approval={}  run={}",
            item["runtime_lock"].as_str().unwrap_or("?"),
            item["package_lock"].as_str().unwrap_or("?"),
            item["packages"].as_u64().unwrap_or(0),
            item["approval"].as_str().unwrap_or("?"),
            if item["run_dir_exists"].as_bool().unwrap_or(false) {
                "ready"
            } else {
                "absent"
            },
        ));
    }
    if !hints.is_empty() {
        lines.push(String::new());
        lines.push("Next:".into());
        for hint in hints {
            lines.push(format!("  {hint}"));
        }
    }
    println!("{}", lines.join("\n"));
    Ok(())
}
