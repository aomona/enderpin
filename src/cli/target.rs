use super::*;

pub(super) fn target_list(cli: &Cli, ws: &Workspace) -> Result<()> {
    let mut rows = Vec::new();
    for (name, entry) in &ws.manifest.targets {
        let resolved = ws.manifest.target(name)?;
        rows.push(serde_json::json!({
            "name": name,
            "type": resolved.kind,
            "minecraft": resolved.minecraft,
            "loader": resolved.loader,
            "loader_version": resolved.loader_version,
            "memory_mib": resolved.memory_mib,
            "profile": entry.profile,
            "groups": resolved.groups,
            "file_groups": resolved.file_groups,
            "packages": resolved.requests.len(),
        }));
    }
    if cli.json() {
        return cli.emit(&rows, "");
    }
    let mut lines = Vec::new();
    for row in &rows {
        let loader = match row["loader_version"].as_str() {
            Some(v) => format!("{} {}", row["loader"].as_str().unwrap_or(""), clean(v)),
            None => row["loader"].as_str().unwrap_or("").to_owned(),
        };
        let profile = row["profile"]
            .as_str()
            .map(|p| format!("  profile={}", clean(p)))
            .unwrap_or_default();
        lines.push(format!(
            "{}  {}  MC {}  {}  {} MiB  {} pkg{}{}",
            clean(row["name"].as_str().unwrap_or("")),
            row["type"].as_str().unwrap_or(""),
            clean(row["minecraft"].as_str().unwrap_or("")),
            loader,
            row["memory_mib"].as_u64().unwrap_or(2048),
            row["packages"].as_u64().unwrap_or(0),
            if row["packages"].as_u64().unwrap_or(0) == 1 {
                ""
            } else {
                "s"
            },
            profile,
        ));
    }
    println!("{}", lines.join("\n"));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn target_add(
    cli: &Cli,
    ws: &mut Workspace,
    name: &str,
    profile: Option<&str>,
    kind: Option<enderpin::model::TargetType>,
    minecraft: Option<&str>,
    loader: Option<&str>,
    loader_version: Option<&str>,
    memory_mib: Option<u32>,
    groups: &[String],
    file_groups: &[String],
    no_sync: bool,
) -> Result<()> {
    ensure!(
        !ws.manifest.targets.contains_key(name),
        "target {name:?} already exists in enderpin.toml"
    );
    let profile_entry = match profile {
        Some(p) => Some(
            ws.manifest
                .profiles
                .get(p)
                .with_context(|| {
                    let available = ws
                        .manifest
                        .profiles
                        .keys()
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ");
                    if available.is_empty() {
                        format!("unknown profile {p:?} (no profiles declared in enderpin.toml)")
                    } else {
                        format!("unknown profile {p:?} (available profiles: {available})")
                    }
                })?
                .clone(),
        ),
        None => None,
    };
    let inherited_kind = profile_entry.as_ref().and_then(|p| p.kind);
    let resolved_kind = match (kind, inherited_kind) {
        (Some(k), _) => Some(k),
        (None, Some(k)) => Some(k),
        (None, None) if cli.interactive() => {
            let options = ["server", "client", "proxy"];
            let labels: Vec<String> = options.iter().map(|s| (*s).to_owned()).collect();
            let chosen = choose("Target type", &labels, 0)?;
            Some(match options[chosen] {
                "client" => enderpin::model::TargetType::Client,
                "proxy" => enderpin::model::TargetType::Proxy,
                _ => enderpin::model::TargetType::Server,
            })
        }
        (None, None) => {
            bail!("target add requires --type client|server|proxy (or --profile specifying one)")
        }
    };
    let inherited_loader = profile_entry
        .as_ref()
        .map(|p| p.loader.as_str())
        .filter(|s| !s.is_empty());
    let resolved_loader = match (loader, inherited_loader) {
        (Some(l), _) => l.to_owned(),
        (None, Some(_)) => String::new(), // inherit from profile
        (None, None) if resolved_kind == Some(enderpin::model::TargetType::Proxy) => {
            "velocity".to_owned()
        }
        (None, None) if cli.interactive() => {
            let mut loaders = vec!["fabric", "vanilla"];
            if resolved_kind == Some(enderpin::model::TargetType::Server) {
                loaders.push("paper");
            }
            let labels: Vec<String> = loaders.iter().map(|s| (*s).to_owned()).collect();
            loaders[choose("Loader", &labels, 0)?].to_owned()
        }
        (None, None) => bail!(
            "target add requires --loader vanilla|fabric|paper|velocity (or --profile specifying one)"
        ),
    };
    let effective_loader = if resolved_loader.is_empty() {
        inherited_loader.unwrap_or("")
    } else {
        resolved_loader.as_str()
    };
    let inherited_loader_version = profile_entry
        .as_ref()
        .and_then(|p| p.loader_version.as_deref());
    let resolved_loader_version = match (loader_version, inherited_loader_version) {
        (Some(v), _) => Some(v.to_owned()),
        (None, Some(_)) => None, // inherit from profile
        (None, None) if effective_loader == "velocity" && cli.interactive() => Some(
            Input::<String>::new()
                .with_prompt("Velocity version (version or version+build)")
                .validate_with(|version: &String| identifier(version))
                .interact_text()?,
        ),
        (None, None) if effective_loader == "velocity" => {
            bail!("Velocity targets require --loader-version VERSION (e.g. 4.2.0+30)")
        }
        (None, None) => None,
    };
    let settings = enderpin::model::Target {
        kind: if profile_entry.is_some() && kind.is_none() {
            None
        } else {
            resolved_kind
        },
        minecraft: minecraft.map(str::to_owned),
        loader: resolved_loader,
        loader_version: resolved_loader_version,
        memory_mib,
        groups: if groups.is_empty() {
            None
        } else {
            Some(groups.to_vec())
        },
        file_groups: if file_groups.is_empty() {
            None
        } else {
            Some(file_groups.to_vec())
        },
        ..Default::default()
    };
    let mut manifest = ws.manifest.clone();
    manifest.targets.insert(
        name.to_owned(),
        enderpin::model::TargetEntry {
            profile: profile.map(str::to_owned),
            settings,
        },
    );
    manifest.validate()?;
    let target_cfg = manifest.target(name)?;
    enderpin::runtime::preflight(&target_cfg, None)?;
    if no_sync {
        ws.save_manifest(manifest)?;
    } else {
        ws.prepare_runtime_for(
            manifest,
            &[name],
            SyncOptions::default(),
            false,
            |side, message| {
                if !cli.json() {
                    eprintln!("{side}: {}", clean(message));
                }
            },
        )?;
    }
    (|| -> Result<()> {
        ws.ensure_layout(&[name])?;
        if no_sync { return Ok(()); }
        let created = enderpin::initialize::configs(ws, &[name], false, |message| {
            if !cli.json() {
                eprintln!("{}", clean(message));
            }
        })?;
        ws.sync(
            ws.manifest.clone(),
            &[name],
            SyncOptions {
                locked: true,
                ..Default::default()
            },
            |_| {},
        )?;
        if !cli.json() && !created.is_empty() {
            eprintln!("Native configuration: {}", created.join(", "));
        }
        Ok(())
    })().with_context(|| format!("Target {name} was saved but setup is incomplete. Fix the error and run enderpin init --target {name}"))?;
    let next = if target_cfg.kind == enderpin::model::TargetType::Server {
        format!("enderpin run --target {name} --accept-eula")
    } else {
        format!("enderpin run --target {name}")
    };
    cli.emit(
        &serde_json::json!({
            "added": name,
            "type": target_cfg.kind,
            "minecraft": target_cfg.minecraft,
            "loader": target_cfg.loader,
            "loader_version": target_cfg.loader_version,
            "synced": !no_sync,
            "next": if no_sync { format!("enderpin sync --target {name}") } else { next.clone() },
        }),
        if no_sync {
            format!("Added target {name}. Next: enderpin sync --target {name}")
        } else {
            format!("Added and synchronized target {name}. Next: {next}")
        },
    )
}
