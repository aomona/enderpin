use super::*;

pub(super) fn apply(
    cli: &Cli,
    ws: &mut Workspace,
    manifest: Manifest,
    plan: Lockfile,
    options: SyncOptions,
) -> Result<()> {
    let names = cli.targets(&manifest)?;
    let targets: Vec<_> = names.iter().map(String::as_str).collect();
    let report = ws.apply(manifest, plan, &targets, options, |p| {
        if !cli.json() {
            eprintln!("{}: {} {}", p.target, p.action, clean(&p.package));
        }
    })?;
    let message = format!(
        "{} added/replaced, {} removed, {} unchanged{}",
        report.added.len(),
        report.removed.len(),
        report.unchanged.len(),
        if report.lock_updated {
            "; lock updated"
        } else {
            ""
        }
    );
    cli.emit(&report, message)
}

pub(super) fn add(
    cli: &Cli,
    ws: &mut Workspace,
    args: &PackageArgs,
    group: Option<&str>,
) -> Result<()> {
    let mut group_targets = Vec::new();
    let names = if let Some(group_name) = group {
        ensure!(
            ws.manifest.groups.contains_key(group_name),
            "unknown package group {group_name:?}{}",
            if ws.manifest.groups.is_empty() {
                " (no groups declared in enderpin.toml)".to_owned()
            } else {
                let available = ws
                    .manifest
                    .groups
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                format!(" (available groups: {available})")
            }
        );
        for target_name in ws.manifest.targets.keys() {
            if ws
                .manifest
                .target(target_name)?
                .groups
                .iter()
                .any(|g| g == group_name)
            {
                group_targets.push(target_name.clone());
            }
        }
        group_targets.clone()
    } else {
        cli.targets(&ws.manifest)?
    };
    let targets: Vec<_> = names.iter().map(String::as_str).collect();
    let (name, mut package) = if args.source.contains("://") {
        enderpin::model::https_url(&args.source)?;
        let kind = args
            .kind
            .context("URL additions require --kind mod|resourcepack|shader|plugin")?;
        let name = args
            .name
            .clone()
            .unwrap_or_else(|| format!("url-{}", &hash_bytes(args.source.as_bytes())[..12]));
        let mut p = Package::modrinth("unused", kind);
        p.modrinth = None;
        p.url = Some(args.source.clone());
        (name, p)
    } else {
        let project = ws.registry.project(&args.source)?;
        let kind = args.kind.unwrap_or(match project.project_type.as_str() {
            "mod"
                if targets.len() == 1
                    && matches!(
                        ws.manifest.target(targets[0])?.loader.as_str(),
                        "paper" | "velocity"
                    ) =>
            {
                Kind::Plugin
            }
            "mod" => Kind::Mod,
            "resourcepack" => Kind::Resourcepack,
            "shader" => Kind::Shader,
            other => bail!("unsupported project type {other}"),
        });
        (
            args.name.clone().unwrap_or(project.slug),
            Package::modrinth(project.id, kind),
        )
    };
    identifier(&name)?;
    package.version = args.version_id.clone();
    package.prerelease = args.prerelease;
    package.optional = args.optional.clone();
    package.filename = args.filename.clone();
    package.validate()?;
    let mut manifest = ws.manifest.clone();
    if let Some(group_name) = group {
        manifest
            .groups
            .get_mut(group_name)
            .context("group missing")?
            .packages
            .insert(name.clone(), package.clone());
        for &side in &targets {
            let disabled = manifest.target(side)?.disabled;
            if disabled.contains(&name) {
                manifest.target_mut(side)?.disabled =
                    Some(disabled.into_iter().filter(|id| id != &name).collect());
            }
        }
    } else {
        for &side in &targets {
            let disabled = manifest.target(side)?.disabled;
            let target = manifest.target_mut(side)?;
            target.packages.insert(name.clone(), package.clone());
            target.disabled = Some(disabled.into_iter().filter(|id| id != &name).collect());
        }
    }
    if let Some(group_name) = group
        && targets.is_empty()
    {
        ws.save_manifest(manifest)?;
        return cli.emit(
            &serde_json::json!({
                "group": group_name,
                "package": name,
                "targets": [],
            }),
            format!(
                "Added {name} to groups.{group_name}. No targets reference {group_name} yet; add groups = [\"{group_name}\"] to a target or profile."
            ),
        );
    }
    let options = SyncOptions::default();
    let mut plan = ws.plan(&manifest, &targets, options)?;
    if cli.interactive()
        && !cli.yes()
        && args.optional.is_empty()
        && choose_optional(ws, &mut manifest, &plan, &targets, &name, group)?
    {
        plan = ws.plan(&manifest, &targets, options)?;
    }
    if group.is_none() && targets.len() > 1 && !cli.json() {
        eprintln!(
            "Tip: added directly to each target ({}). Use --group <NAME> to keep shared declarations in [groups.<NAME>.packages].",
            targets.join(", ")
        );
    }
    let report = ws.apply(manifest, plan, &targets, options, |p| {
        if !cli.json() {
            eprintln!("{}: {} {}", p.target, p.action, clean(&p.package));
        }
    })?;
    let message = format!(
        "{} added/replaced, {} removed, {} unchanged{}",
        report.added.len(),
        report.removed.len(),
        report.unchanged.len(),
        if report.lock_updated {
            "; lock updated"
        } else {
            ""
        }
    );
    cli.emit(&report, message)
}

fn choose_optional(
    ws: &mut Workspace,
    manifest: &mut Manifest,
    plan: &Lockfile,
    targets: &[&str],
    name: &str,
    group: Option<&str>,
) -> Result<bool> {
    let mut optional = BTreeMap::new();
    for &side in targets {
        if let Some(target) = plan.targets.get(side) {
            for root in target
                .packages
                .iter()
                .filter(|p| p.roots.iter().any(|r| r == name))
            {
                for dependency in &root.optional {
                    if let Some(id) = &dependency.project {
                        let project = ws.registry.project(id)?;
                        optional.insert(
                            id.clone(),
                            format!(
                                "{} — {}",
                                clean(&project.title),
                                clean(&project.description)
                            ),
                        );
                    }
                }
            }
        }
    }
    if !optional.is_empty() {
        let values: Vec<_> = optional.into_iter().collect();
        let selected = MultiSelect::new()
            .with_prompt(format!(
                "{name} • Optional dependencies (Space: toggle, Enter: continue)"
            ))
            .items(values.iter().map(|(_, text)| text))
            .interact_opt()?
            .context("cancelled")?;
        let chosen: Vec<String> = selected.iter().map(|&i| values[i].0.clone()).collect();
        if let Some(group_name) = group {
            manifest
                .groups
                .get_mut(group_name)
                .context("group missing")?
                .packages
                .get_mut(name)
                .context("new package missing")?
                .optional = chosen;
        } else {
            for &side in targets {
                manifest
                    .target_mut(side)?
                    .packages
                    .get_mut(name)
                    .context("new package missing")?
                    .optional = chosen.clone();
            }
        }
        return Ok(!selected.is_empty());
    }
    Ok(false)
}

pub(super) fn install_selection(
    cli: &Cli,
    ws: &mut Workspace,
    side: &str,
    kind: Kind,
    hits: Vec<picker::Choice>,
) -> Result<()> {
    let mut manifest = ws.manifest.clone();
    let config = manifest.target(side)?;
    let mut names = Vec::new();
    let mut disabled = config.disabled.clone();
    for picker::Choice { hit, pin } in hits {
        eprintln!("Checking {}…", clean(&hit.title));
        let project = ws.registry.project(&hit.project_id)?;
        let release = ws
            .registry
            .compatible_versions(&project.id, &config.minecraft, &config.loader, kind)?
            .into_iter()
            .find(|v| {
                pin.as_deref()
                    .map_or(v.version_type == "release", |id| v.id == id)
                    && v.compatible(&config.minecraft, &config.loader, kind)
                    && v.default_enabled(&project, config.side(), kind)
            });
        let Some(version) = release else {
            eprintln!(
                "Skipped {}: no compatible release for {side}",
                clean(&project.title)
            );
            continue;
        };
        let name = project.slug;
        identifier(&name)?;
        ensure!(
            !config.packages.contains_key(&name) && !names.contains(&name),
            "{name} is already declared"
        );
        eprintln!(
            "  {}  {}",
            clean(&project.title),
            clean(&version.version_number)
        );
        disabled.retain(|id| id != &name);
        let mut package = Package::modrinth(project.id, kind);
        package.version = pin;
        manifest
            .target_mut(side)?
            .packages
            .insert(name.clone(), package);
        names.push(name);
    }
    if names.is_empty() {
        return Ok(());
    }
    if disabled != config.disabled {
        manifest.target_mut(side)?.disabled = Some(disabled);
    }
    let options = SyncOptions::default();
    let mut plan = ws.plan(&manifest, &[side], options)?;
    if !cli.yes() {
        let mut changed = false;
        for name in &names {
            changed |= choose_optional(ws, &mut manifest, &plan, &[side], name, None)?;
        }
        if changed {
            plan = ws.plan(&manifest, &[side], options)?;
        }
        eprintln!("\n{side}  ·  {}  ·  {}", config.minecraft, config.loader);
        let old = ws.lockfile.targets.get(side);
        for p in &plan.targets[side].packages {
            if old.is_some_and(|t| {
                t.packages
                    .iter()
                    .any(|prev| prev.key == p.key && prev.sha512 == p.sha512)
            }) {
                continue;
            }
            let label = if p.roots.iter().any(|r| names.contains(r)) {
                "project"
            } else {
                "dependency"
            };
            eprintln!(
                "  + {}  {}  ({label})",
                clean(&p.name),
                clean(p.version_number.as_deref().unwrap_or(""))
            );
        }
        if !Confirm::new()
            .with_prompt(format!("Add {} to {side}?", names.join(", ")))
            .default(false)
            .interact()?
        {
            return Ok(());
        }
    }
    apply(cli, ws, manifest, plan, options)
}
