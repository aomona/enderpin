use super::*;

pub(super) fn choose(prompt: &str, items: &[String], default: usize) -> Result<usize> {
    FuzzySelect::new()
        .with_prompt(format!(
            "{prompt} (type to search, Enter: select, Esc: cancel)"
        ))
        .items(items)
        .default(default)
        .max_length(12)
        .interact_opt()?
        .context("setup cancelled")
}

fn setup_mod(
    registry: &mut enderpin::registry::Modrinth,
    id: &str,
    minecraft: &str,
    loader: &str,
    scope: Scope,
) -> Result<(String, Package)> {
    let project = registry.project(id)?;
    ensure!(
        project.project_type == "mod",
        "{} is not a mod",
        clean(&project.title)
    );
    let version = registry
        .versions(&project.id)?
        .into_iter()
        .find(|version| {
            version.version_type == "release"
                && version.compatible(minecraft, loader, Kind::Mod)
                && scope
                    .sides()
                    .iter()
                    .any(|&side| version.default_enabled(&project, side, Kind::Mod))
        })
        .context("no compatible released mod version for the selected target")?;
    let mut package = Package::modrinth(project.id, Kind::Mod);
    package.version = Some(version.id);
    package.validate()?;
    Ok((project.slug, package))
}

fn choose_mods(
    registry: &mut enderpin::registry::Modrinth,
    minecraft: &str,
    loader: &str,
    scope: Scope,
    selected: &mut BTreeMap<String, Package>,
) -> Result<()> {
    let search = || -> Result<String> {
        Ok(Input::<String>::new()
            .with_prompt("Search Modrinth mods (empty: finish selection)")
            .allow_empty(true)
            .validate_with(|query: &String| -> Result<(), &str> {
                if query.len() <= 400 {
                    Ok(())
                } else {
                    Err("Use at most 400 bytes")
                }
            })
            .interact_text()?)
    };
    let mut query = search()?;
    let mut offset = 0;
    while !query.is_empty() {
        eprintln!("Searching Modrinth...");
        let results = registry.search(&query, minecraft, loader, Kind::Mod, offset)?;
        let next = offset + (results.hits.len() as u64);
        let more = !results.hits.is_empty() && next < results.total_hits;
        loop {
            let mut rows: Vec<_> = results
                .hits
                .iter()
                .map(|hit| {
                    format!(
                        "[{}] {} ({})",
                        if selected.contains_key(&hit.slug) {
                            "x"
                        } else {
                            " "
                        },
                        clean(&hit.title),
                        clean(&hit.slug)
                    )
                })
                .collect();
            let count = rows.len();
            rows.extend([
                "Search again".into(),
                format!("Finish selection ({} mods)", selected.len()),
            ]);
            if more {
                rows.push("Next page".into());
            }
            let index = choose("Mods — select to add/remove", &rows, 0)?;
            if index < count {
                let hit = &results.hits[index];
                if selected.remove(&hit.slug).is_none() {
                    match setup_mod(registry, &hit.project_id, minecraft, loader, scope) {
                        Ok((name, package)) => {
                            selected.insert(name, package);
                        }
                        Err(error) => {
                            eprintln!("{}: {}", clean(&hit.title), clean(&format!("{error:#}")))
                        }
                    }
                }
            } else if index == count {
                query = search()?;
                offset = 0;
                break;
            } else if index == count + 1 {
                return Ok(());
            } else {
                offset = next;
                break;
            }
        }
    }
    Ok(())
}

pub(super) fn init(cli: &Cli, args: &Init) -> Result<()> {
    ensure!(
        args.path.is_none() || cli.directory.is_none(),
        "choose enderpin init DIRECTORY or enderpin -C DIRECTORY init; do not specify both"
    );
    let version = args.minecraft.as_deref();
    let loader = args.loader.as_deref();
    let root = args
        .path
        .as_deref()
        .unwrap_or_else(|| cli.workspace_directory());
    if enderpin::storage::read_optional(root, "enderpin.toml")?.is_some() {
        ensure!(
            args.minecraft.is_none()
                && args.loader.is_none()
                && args.loader_version.is_none()
                && args.mods.is_empty()
                && args.kind.is_none(),
            "workspace already has enderpin.toml; to add a new target use `enderpin target add <NAME> --type server|client|proxy --loader ...`, or edit enderpin.toml directly"
        );
        let cache = cli
            .cache_dir
            .clone()
            .map(Ok)
            .unwrap_or_else(Cache::default_path)?;
        let mut ws = Workspace::open(root, &cache)?;
        let names = cli.targets(&ws.manifest)?;
        let targets: Vec<_> = names.iter().map(String::as_str).collect();
        ws.ensure_layout(&targets)?;
        ws.prepare_runtime(&targets, SyncOptions::default(), false, |name, message| {
            eprintln!("{name}: {}", clean(message))
        })?;
        let created = enderpin::initialize::configs(&mut ws, &targets, false, |message| {
            eprintln!("{}", clean(message))
        })?;
        ws.sync(
            ws.manifest.clone(),
            &targets,
            SyncOptions {
                locked: true,
                ..Default::default()
            },
            |_| {},
        )?;
        println!("Initialized native configuration: {}", created.join(", "));
        return Ok(());
    }
    let scope = if args.target == "all" {
        ensure!(args.kind.is_none(), "--type selects a single target");
        Scope::All
    } else {
        match args.kind {
            Some(enderpin::model::TargetType::Client) => Scope::Client,
            Some(_) => Scope::Server,
            None if args.target == "client" => Scope::Client,
            None if args.target == "server" || args.loader.as_deref() == Some("velocity") => {
                Scope::Server
            }
            None => bail!("creating a named target requires --type client, server or proxy"),
        }
    };
    ensure!(
        cli.interactive() || (version.is_some() && loader.is_some()),
        "init needs a terminal or explicit choices; use enderpin init --minecraft VERSION --loader vanilla|fabric|paper|velocity --no-interactive"
    );
    let root = args
        .path
        .as_deref()
        .unwrap_or_else(|| cli.workspace_directory());
    ensure!(
        enderpin::storage::read_optional(root, "enderpin.toml")?.is_none()
            && enderpin::storage::read_optional(root, "enderpin.lock")?.is_none(),
        "workspace already exists; use enderpin add, sync or run, or enderpin init <NEW_DIRECTORY>"
    );
    let interactive = cli.interactive() && (version.is_none() || loader.is_none());
    let minecraft = if let Some(version) = version {
        identifier(version)?;
        version.to_owned()
    } else {
        eprintln!("Loading Minecraft versions...");
        let versions = enderpin::runtime::minecraft_versions()?;
        ensure!(!versions.is_empty(), "no Minecraft versions available");
        let rows: Vec<_> = versions
            .iter()
            .map(|v| format!("{} ({})", clean(&v.id), clean(&v.kind)))
            .collect();
        let default = versions
            .iter()
            .position(|v| v.kind == "release")
            .unwrap_or(0);
        versions[choose("Minecraft version", &rows, default)?]
            .id
            .clone()
    };
    let loader = if let Some(loader) = loader {
        loader.to_owned()
    } else {
        let mut loaders = vec!["vanilla", "fabric"];
        if matches!(scope, Scope::Server) {
            loaders.extend(["paper", "velocity"]);
        }
        let labels = loaders
            .iter()
            .map(|name| name.to_string())
            .collect::<Vec<_>>();
        loaders[choose("Mod loader", &labels, 0)?].to_owned()
    };
    ensure!(
        !matches!(scope, Scope::All) || !matches!(loader.as_str(), "paper" | "velocity"),
        "Paper and Velocity require a single server/proxy target"
    );
    let loader_version = if loader == "velocity" && args.loader_version.is_none() {
        Some(
            Input::<String>::new()
                .with_prompt("Velocity version (version or version+build)")
                .validate_with(|version: &String| identifier(version))
                .interact_text()?,
        )
    } else {
        args.loader_version.clone()
    };
    ensure!(
        args.mods.is_empty() || loader == "fabric",
        "--mods requires --loader fabric; use enderpin add for plugins or other packages"
    );
    let mut manifest = Workspace::quick_manifest(minecraft.clone())?;
    for side in scope.sides() {
        let target = manifest.target_mut(side.name())?;
        target.loader = loader.clone();
        target.loader_version = loader_version.clone();
        if loader == "velocity" {
            target.kind = Some(enderpin::model::TargetType::Proxy);
        }
    }
    manifest.validate()?;
    for side in scope.sides() {
        enderpin::runtime::preflight(&manifest.target(side.name())?, None)?;
    }
    let mut registry = enderpin::registry::Modrinth::default();
    let mut selected = BTreeMap::new();
    for id in &args.mods {
        let (name, package) = setup_mod(&mut registry, id, &minecraft, &loader, scope)?;
        selected.insert(name, package);
    }
    if interactive && !cli.yes() && loader == "fabric" {
        choose_mods(&mut registry, &minecraft, &loader, scope, &mut selected)?;
    }
    eprintln!(
        "\nMinecraft {minecraft} / {loader} / {}\nMods: {}\nDirectory: {}",
        match scope {
            Scope::Client => "client",
            Scope::Server => "server",
            Scope::All => "client + server",
        },
        if selected.is_empty() {
            "none".into()
        } else {
            selected.keys().cloned().collect::<Vec<_>>().join(", ")
        },
        root.display()
    );
    if interactive && !cli.yes() {
        ensure!(
            Confirm::new()
                .with_prompt("Create workspace and download files?")
                .default(true)
                .interact()?,
            "setup cancelled"
        );
    }
    let mut names: Vec<String> = scope
        .sides()
        .iter()
        .map(|side| side.name().to_owned())
        .collect();
    manifest.targets.retain(|name, _| names.contains(name));
    if matches!(scope, Scope::All) && !selected.is_empty() {
        manifest.groups.insert(
            "common".into(),
            enderpin::model::Group { packages: selected },
        );
        for name in &names {
            manifest.target_mut(name)?.groups = Some(vec!["common".into()]);
        }
    } else {
        for name in &names {
            manifest.target_mut(name)?.packages = selected.clone();
        }
    }
    if args.target != "all" {
        let mut entry = manifest
            .targets
            .remove(&names[0])
            .context("initial target missing")?;
        if let Some(kind) = args.kind {
            entry.kind = Some(kind);
        }
        manifest.targets.insert(args.target.clone(), entry);
        names = vec![args.target.clone()];
    }
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    Workspace::init_manifest(root, manifest, &names)?;
    let cache = cli
        .cache_dir
        .clone()
        .map(Ok)
        .unwrap_or_else(Cache::default_path)?;
    let mut ws = Workspace::open(root, &cache)?;
    ws.registry = registry;
    ws.prepare_runtime(&names, SyncOptions::default(), false, |side, message| {
        eprintln!("{}: {}", side, clean(message));
    })
    .with_context(|| {
        format!(
            "workspace saved in {}; from that directory retry enderpin sync --target {}",
            root.display(),
            match scope {
                Scope::Client => "client",
                Scope::Server => "server",
                Scope::All => "all",
            }
        )
    })?;
    let created = enderpin::initialize::configs(&mut ws, &names, false, |message| {
        eprintln!("{}", clean(message))
    })?;
    ws.sync(
        ws.manifest.clone(),
        &names,
        SyncOptions {
            locked: true,
            ..Default::default()
        },
        |_| {},
    )?;
    eprintln!("Native configuration: {}", created.join(", "));
    eprintln!("Setup complete. Workspace: {}", root.display());
    eprintln!(
        "From that directory, run: enderpin run --target {}",
        names[0]
    );
    if !matches!(scope, Scope::Client) && loader != "velocity" {
        eprintln!(
            "Server: review the Minecraft EULA, then run enderpin run --target {} --accept-eula.",
            names[0]
        );
    }
    Ok(())
}
