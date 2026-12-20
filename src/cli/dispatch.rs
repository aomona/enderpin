use super::*;

pub(super) fn run(cli: &Cli) -> Result<()> {
    if let Command::Sync { options, .. } = &cli.command
        && options.dry_run
    {
        return sync::preview(cli, options);
    }
    if let Command::Status { target, .. } = &cli.command {
        return show_status(cli, target.as_deref());
    }
    if let Command::Diff {
        target,
        from,
        format,
        ..
    } = &cli.command
    {
        return show_diff(cli, target.as_deref(), from.as_deref(), *format);
    }
    if let Command::Wrapper { version, force } = &cli.command {
        let root = cli.workspace_directory();
        enderpin::wrapper::check_destination(root, *force)?;
        eprintln!("Verifying Enderpin release assets for all supported platforms...");
        enderpin::wrapper::Wrapper::download(version.as_deref())?.write(root, *force)?;
        eprintln!(
            "Created enderpinw, enderpinw.ps1 and enderpin-wrapper.properties. Commit all three files."
        );
        return Ok(());
    }
    if let Command::Init(args) = &cli.command {
        return init(cli, args);
    }
    if let Command::Login { client_id } = &cli.command {
        let cancelled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let signal = cancelled.clone();
        ctrlc::set_handler(move || {
            signal.store(true, std::sync::atomic::Ordering::Relaxed);
        })?;
        let session = enderpin::auth::login(
            client_id,
            |prompt| {
                eprintln!(
                    "Open {} and enter {} (expires in {} seconds).",
                    prompt.verification_uri, prompt.user_code, prompt.expires_in
                );
                Ok(())
            },
            || cancelled.load(std::sync::atomic::Ordering::Relaxed),
        )?;
        return cli.emit(
            &serde_json::json!({"name": session.name, "uuid": session.uuid}),
            format!(
                "Signed in as {}. Credential saved in the OS credential store.",
                session.name
            ),
        );
    }
    if matches!(cli.command, Command::Logout) {
        enderpin::auth::logout()?;
        return cli.emit(&serde_json::json!({"signed_out": true}), "Enderpin credential removed and broker access revoked. Existing server connections are not disconnected.");
    }
    let cache = cli
        .cache_dir
        .clone()
        .map(Ok)
        .unwrap_or_else(Cache::default_path)?;
    let mut ws = Workspace::open(cli.workspace_directory(), &cache)?;
    if let Command::Target { action } = &cli.command {
        return match action {
            TargetCommand::List { .. } => target_list(cli, &ws),
            TargetCommand::Add {
                name,
                profile,
                kind,
                minecraft,
                loader,
                loader_version,
                memory_mib,
                groups,
                file_groups,
                no_sync,
                ..
            } => target_add(
                cli,
                &mut ws,
                name,
                profile.as_deref(),
                *kind,
                minecraft.as_deref(),
                loader.as_deref(),
                loader_version.as_deref(),
                *memory_mib,
                groups,
                file_groups,
                *no_sync,
            ),
        };
    }
    if let Command::Add { package, group, .. } = &cli.command {
        return add(cli, &mut ws, package, group.as_deref());
    }
    let names = cli.targets(&ws.manifest)?;
    let targets: Vec<_> = names.iter().map(String::as_str).collect();
    match &cli.command {
        Command::Permissions { action, .. } => {
            use enderpin::sandbox::permissions::{self, Local};
            let side = cli.single_target(&ws.manifest)?;
            let mut local = Local::load(&ws, &side)?;
            match action {
                None => return edit_permissions(cli, &mut ws, &side),
                Some(PermissionCommand::Show) => {
                    let plan = permissions::plan(&ws, &side)?;
                    let fingerprint = plan.fingerprint()?;
                    let approved = local.approved.as_deref() == Some(&fingerprint);
                    return cli.emit(
                        &serde_json::json!({"fingerprint": fingerprint, "approved": approved, "plan": plan}),
                        format!(
                            "{}\nApproval: {}{}",
                            permission_text(&plan),
                            if approved { "current" } else { "needed" },
                            if approved {
                                String::new()
                            } else {
                                format!(
                                    "\nReview and approve: enderpin permissions approve --target {side}\nNon-interactive:    enderpin permissions approve --target {side} {fingerprint}"
                                )
                            }
                        ),
                    );
                }
                Some(PermissionCommand::Approve { fingerprint }) => {
                    approve_permissions(cli, &ws, &side, fingerprint.as_deref())?;
                    return cli.emit(
                        &serde_json::json!({"updated": true, "approved": true}),
                        "Permissions approved",
                    );
                }
                Some(PermissionCommand::Revoke) => local.approved = None,
                Some(PermissionCommand::AllowFolder { path, write }) => {
                    allow_folder(&ws, &mut local, path, *write)?
                }
                Some(PermissionCommand::RemoveFolder { path }) => {
                    // Also permit removing a saved absolute path after its directory disappeared.
                    let path = path.canonicalize().unwrap_or_else(|_| path.clone());
                    ensure!(
                        local.folders.iter().any(|folder| folder.path == path),
                        "folder is not granted; inspect permissions or use its saved absolute path"
                    );
                    local.folders.retain(|folder| folder.path != path);
                    local.approved = None;
                }
            }
            local.save(&ws, &side)?;
            cli.emit(
                &serde_json::json!({"updated": true, "approved": local.approved.is_some()}),
                "Local permissions updated",
            )
        }
        Command::Run {
            service,
            port,
            no_sandbox,
            offline,
            no_network,
            accept_eula,
            memory,
            demo,
            connect,
            jvm_args,
            ..
        } => {
            let side_owned = cli.single_target(&ws.manifest)?;
            let side = side_owned.as_str();
            let config = ws.manifest.target(side)?;
            let kind = config.side();
            ensure!(
                !*service || kind == Side::Server,
                "--service is only for servers"
            );
            let stop_command = if ws.manifest.target(side)?.loader == "velocity" {
                "end"
            } else {
                "stop"
            };
            ensure!(
                port.is_none() || kind == Side::Server,
                "--port is only for servers"
            );
            ensure!(!*demo || kind == Side::Client, "--demo is only for clients");
            ensure!(
                !*accept_eula || kind == Side::Server,
                "--accept-eula is only for servers"
            );
            if !*demo {
                enderpin::runtime::preflight(&config, ws.lockfile.runtimes.get(side))?;
            }
            ws.sync(
                ws.manifest.clone(),
                &[side],
                SyncOptions {
                    locked: true,
                    offline: *offline,
                    ..Default::default()
                },
                |_| {},
            )?;
            let plan = enderpin::sandbox::permissions::plan(&ws, side)?;
            let local = enderpin::sandbox::permissions::Local::load(&ws, side)?;
            if !no_sandbox && local.approved.as_deref() != Some(&plan.fingerprint()?) {
                approve_permissions(cli, &ws, side, None)?;
            }
            let stopping = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let signal = stopping.clone();
            ctrlc::set_handler(move || {
                signal.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            })?;
            let session = if kind == Side::Client && !*demo && plan.effective.account_authentication
            {
                Some(enderpin::auth::session()?)
            } else {
                None
            };
            let mut game = enderpin::launch::start(
                ws,
                side,
                enderpin::launch::LaunchOptions {
                    sandbox: !no_sandbox,
                    offline: *offline,
                    network: !no_network,
                    accept_eula: *accept_eula,
                    memory_mib: memory.unwrap_or(config.memory_mib),
                    port: *port,
                    connect: connect.clone(),
                    jvm_args: jvm_args.clone(),
                },
                session.as_ref(),
                *demo,
                |message| eprintln!("{}: {}", side, clean(message)),
            )?;
            eprintln!(
                "{} {} started (PID {}). Press Ctrl-C to stop.",
                if *no_sandbox {
                    "Unconfined"
                } else {
                    "Sandboxed"
                },
                side,
                game.id()
            );
            let (sender, receiver) = std::sync::mpsc::channel();
            if kind == Side::Server && !service {
                std::thread::spawn(move || {
                    use std::io::BufRead;
                    for line in io::stdin().lock().lines() {
                        let Ok(line) = line else {
                            break;
                        };
                        if sender.send(line).is_err() {
                            return;
                        }
                    }
                    let _ = sender.send(stop_command.into());
                });
            }
            let mut stop_requested = false;
            loop {
                if let Some(status) = game.try_wait()? {
                    ensure!(
                        status.success() || (kind == Side::Client && stop_requested),
                        "{} exited with {status}",
                        side
                    );
                    return Ok(());
                }
                if stopping.load(std::sync::atomic::Ordering::Relaxed) > 0 && !stop_requested {
                    game.stop(kind)?;
                    stop_requested = true;
                    eprintln!("Waiting for shutdown (Ctrl-C again forces termination).");
                }
                while let Ok(line) = receiver.try_recv() {
                    game.console(&line)?;
                    if line.trim() == stop_command {
                        stop_requested = true;
                    }
                }
                if stopping.load(std::sync::atomic::Ordering::Relaxed) > 1 {
                    game.kill()?;
                    bail!("game was forcibly terminated after shutdown request");
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        Command::Sync { .. } | Command::Update { .. } => {
            let options = match &cli.command {
                Command::Sync { options, .. } => options.sync_options(),
                _ => SyncOptions {
                    update: true,
                    ..Default::default()
                },
            };
            let prepared =
                ws.prepare_runtime(&targets, options, options.update, |side, message| {
                    if !cli.json() {
                        eprintln!("{}: {}", side, clean(message));
                    }
                })?;
            let summary: Vec<_> = prepared.iter().map(|(side, runtime)| serde_json::json!({"target": side, "java": runtime.java, "classpath_entries": runtime.classpath.len(), "assets": runtime.assets})).collect();
            cli.emit(&summary, "Runtimes, packages and shared files synchronized")
        }
        Command::Config { .. }
        | Command::Status { .. }
        | Command::Diff { .. }
        | Command::Target { .. }
        | Command::Init(_)
        | Command::Wrapper { .. }
        | Command::Login { .. }
        | Command::Logout => {
            unreachable!()
        }
        Command::Add { .. } => unreachable!(),
        Command::Remove { name, .. } => {
            identifier(name)?;
            let mut manifest = ws.manifest.clone();
            let mut found = false;
            for &side in &targets {
                let effective = manifest.target(side)?;
                if effective.requests.contains_key(name) {
                    found = true;
                    manifest.target_mut(side)?.packages.remove(name);
                    // Only record in `disabled` when a group or profile would still reintroduce it.
                    let still_inherited = manifest.target(side)?.requests.contains_key(name);
                    if still_inherited {
                        let target = manifest.target_mut(side)?;
                        let mut disabled = effective.disabled;
                        if !disabled.contains(name) {
                            disabled.push(name.clone());
                        }
                        target.disabled = Some(disabled);
                    }
                }
            }
            ensure!(found, "{name} is not a package in the selected targets");
            let options = SyncOptions::default();
            let plan = ws.plan(&manifest, &targets, options)?;
            apply(cli, &mut ws, manifest, plan, options)
        }
        Command::Search {
            query,
            kind,
            offset,
            ..
        } => {
            let side_owned = cli.single_target(&ws.manifest)?;
            let side = side_owned.as_str();
            let results = ws.registry.search(
                query,
                &ws.manifest.target(side)?.minecraft,
                &ws.manifest.target(side)?.loader,
                *kind,
                *offset,
            )?;
            if !cli.interactive() {
                let rows = results
                    .hits
                    .iter()
                    .map(|p| {
                        format!(
                            "{}\t{}\t{}",
                            clean(&p.slug),
                            clean(&p.project_id),
                            clean(&p.title)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                return cli.emit(&results, rows);
            }
            if results.hits.is_empty() {
                println!("No matching projects");
                return Ok(());
            }
            let rows: Vec<_> = results
                .hits
                .iter()
                .map(|p| format!("{} ({})", clean(&p.title), clean(&p.slug)))
                .collect();
            let Some(index) = Select::new()
                .with_prompt(format!(
                    "{} / {} / {} — choose a project (Esc: cancel)",
                    side,
                    clean(&ws.manifest.target(side)?.minecraft),
                    clean(&ws.manifest.target(side)?.loader)
                ))
                .items(&rows)
                .interact_opt()?
            else {
                return Ok(());
            };
            let hit = &results.hits[index];
            let project = ws.registry.project(&hit.project_id)?;
            let config = ws.manifest.target(side)?;
            let version = ws.registry.versions(&project.id)?.into_iter().find(|v| {
                v.version_type == "release"
                    && v.compatible(&config.minecraft, &config.loader, *kind)
            });
            println!(
                "{}\n{}\nType: {:?}\nTarget: {} / {} / {}\nVersion: {}\n",
                clean(&project.title),
                clean(&project.description),
                kind,
                side,
                clean(&ws.manifest.target(side)?.minecraft),
                clean(&ws.manifest.target(side)?.loader),
                version
                    .as_ref()
                    .map(|v| clean(&v.version_number))
                    .unwrap_or_else(|| "No compatible release".into())
            );
            if version.is_none()
                || (!cli.yes()
                    && !Confirm::new()
                        .with_prompt("Add this project?")
                        .default(false)
                        .interact()?)
            {
                return Ok(());
            }
            add(
                cli,
                &mut ws,
                &PackageArgs {
                    source: hit.project_id.clone(),
                    name: None,
                    kind: Some(*kind),
                    version_id: None,
                    prerelease: false,
                    optional: vec![],
                    filename: None,
                },
                None,
            )
        }
        Command::List { .. } => {
            let mut rows = vec![];
            for &side in &targets {
                let config = ws.manifest.target(side)?;
                if let Some(target) = ws.lockfile.targets.get(side) {
                    let stale = target.fingerprint != ws.manifest.fingerprint(side)?;
                    for package in &target.packages {
                        rows.push(
                            serde_json::json!({"target": side, "stale": stale, "package": package}),
                        );
                    }
                    if !cli.json() {
                        println!(
                            "{} ({} {}, {} package{}){}",
                            side,
                            clean(&config.loader),
                            clean(&config.minecraft),
                            target.packages.len(),
                            if target.packages.len() == 1 { "" } else { "s" },
                            if stale {
                                format!(" [lock stale — run: enderpin sync --target {side}]")
                            } else {
                                String::new()
                            }
                        );
                        if target.packages.is_empty() {
                            println!("  (no packages locked)");
                        }
                        for p in &target.packages {
                            println!(
                                "  {}  {}{}",
                                clean(&p.name),
                                clean(p.version_number.as_deref().unwrap_or("URL")),
                                if p.roots.is_empty() {
                                    " (dependency)"
                                } else {
                                    ""
                                }
                            );
                        }
                    }
                } else if !cli.json() {
                    println!(
                        "{} ({} {}) [not locked — run: enderpin sync --target {side}]",
                        side,
                        clean(&config.loader),
                        clean(&config.minecraft)
                    );
                }
            }
            if cli.json() {
                cli.emit(&rows, "")?;
            }
            Ok(())
        }
        command => {
            let options = match command {
                Command::Lock { offline, .. } => SyncOptions {
                    offline: *offline,
                    lock_only: true,
                    ..Default::default()
                },
                Command::Restore {
                    offline, no_ignore, ..
                } => SyncOptions {
                    locked: true,
                    restore: true,
                    offline: *offline,
                    no_ignore: *no_ignore,
                    ..Default::default()
                },
                _ => unreachable!(),
            };
            let manifest = ws.manifest.clone();
            let plan = ws.plan(&manifest, &targets, options)?;
            apply(cli, &mut ws, manifest, plan, options)
        }
    }
}
