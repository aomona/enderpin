use super::*;

pub(super) fn permission_text(plan: &enderpin::sandbox::permissions::Plan) -> String {
    let settings = &plan.effective;
    let access = |allowed| if allowed { "allowed" } else { "denied" };
    let mut lines = vec![
        format!(
            "{} — Minecraft {} / {}{}",
            plan.target,
            clean(&plan.minecraft),
            clean(&plan.loader),
            plan.loader_version
                .as_ref()
                .map(|v| format!(" {}", clean(v)))
                .unwrap_or_default()
        ),
        format!(
            "Workspace: {}",
            clean(&plan.workspace.display().to_string())
        ),
        format!(
            "Network (internet, LAN, listening): {}",
            access(settings.network)
        ),
        format!(
            "Game folder: {}",
            if settings.files.game.writable() {
                "read/write"
            } else {
                "read-only"
            }
        ),
    ];
    if !plan.shared_files.is_empty() {
        lines.push("Shared files (approval includes their installed contents):".into());
        lines.extend(
            plan.shared_files
                .keys()
                .map(|path| format!("  {}", clean(path))),
        );
    }
    if settings.files.game.writable() && !settings.files.read_only.is_empty() {
        lines.push(format!(
            "Read-only game folders: {}",
            settings
                .files
                .read_only
                .iter()
                .map(|d| d.name())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if plan.side == Side::Client {
        lines.push(format!(
            "Account authentication via host: {} (independent of game network)",
            access(settings.account_authentication)
        ));
        lines.push(format!(
            "Audio: {}; narrator: {}; skin cache: {}",
            access(settings.audio),
            access(settings.narrator),
            access(settings.skin_cache)
        ));
        lines.push(format!(
            "Desktop integration: {}; graphics cache: {}",
            access(settings.desktop_integration),
            access(settings.graphics_cache)
        ));
        lines.push(format!(
            "Import files with host confirmation: {}",
            access(settings.import_files)
        ));
        lines.push(format!(
            "Open web links: {}; open folders/screenshots: {}",
            access(settings.open_links),
            access(settings.open_folders)
        ));
        if plan.platform == "macos" {
            lines.push(format!(
                "Microphone: {}; clipboard: {}",
                access(settings.microphone == Some(true)),
                access(settings.clipboard_allowed())
            ));
        }
    }
    if !plan.jvm_args.is_empty() {
        lines.push(format!(
            "JVM arguments from enderpin.toml: {}",
            plan.jvm_args
                .iter()
                .map(|arg| clean(arg))
                .collect::<Vec<_>>()
                .join(" ")
        ));
    }
    lines.push(format!("External folders: {}", plan.folders.len()));
    for folder in &plan.folders {
        lines.push(format!(
            "  {} — {}",
            clean(&folder.path.display().to_string()),
            if folder.write {
                "read/write"
            } else {
                "read-only"
            }
        ));
    }
    lines.push(format!(
        "Packages: {} (adding or updating one requires approval again)",
        plan.packages.len()
    ));
    for package in &plan.packages {
        lines.push(format!(
            "  {}{} [file {}]",
            clean(&package.name),
            package
                .version
                .as_ref()
                .map(|v| format!(" {}", clean(v)))
                .unwrap_or_default(),
            &package.sha512[..12]
        ));
    }
    lines.extend(plan.limitations.iter().map(|note| clean(note)));
    lines.join("\n")
}

pub(super) fn approve_permissions(
    cli: &Cli,
    ws: &Workspace,
    side: &str,
    fingerprint: Option<&str>,
) -> Result<()> {
    use enderpin::sandbox::permissions::{self, Local};
    let plan = permissions::plan(ws, side)?;
    let current = plan.fingerprint()?;
    if let Some(fingerprint) = fingerprint {
        ensure!(
            fingerprint == current,
            "permission plan changed; inspect permissions show again"
        );
    } else {
        ensure!(
            cli.interactive(),
            "permission approval needs a terminal; for automation use permissions show --json, then permissions approve <fingerprint>; --yes does not approve permissions"
        );
        eprintln!("{}", permission_text(&plan));
        ensure!(
            Confirm::new()
                .with_prompt("Approve this game and these packages on this PC?")
                .default(false)
                .interact()?,
            "permissions were not approved"
        );
    }
    // Recheck after the prompt, in case an installed file changed while it was displayed.
    ensure!(
        permissions::plan(ws, side)?.fingerprint()? == current,
        "permission plan changed; review it again"
    );
    let mut local = Local::load(ws, side)?;
    local.approved = Some(current);
    local.save(ws, side)
}

fn edit_switches(switches: &mut [(&str, &mut bool)]) -> Result<()> {
    let selected = MultiSelect::new()
        .with_prompt("Allowed access — Space to toggle, Enter to keep, Esc to cancel")
        .items(switches.iter().map(|(label, _)| *label).collect::<Vec<_>>())
        .defaults(
            &switches
                .iter()
                .map(|(_, value)| **value)
                .collect::<Vec<_>>(),
        )
        .interact_opt()?;
    if let Some(selected) = selected {
        for (index, (_, value)) in switches.iter_mut().enumerate() {
            **value = selected.contains(&index);
        }
    }
    Ok(())
}

pub(super) fn allow_folder(
    ws: &Workspace,
    local: &mut enderpin::sandbox::permissions::Local,
    path: &std::path::Path,
    write: bool,
) -> Result<()> {
    use enderpin::sandbox::permissions::{FolderGrant, validate_folders};
    let path = path.canonicalize().context("folder must already exist")?;
    let mut folders = local.folders.clone();
    folders.retain(|folder| folder.path != path);
    folders.push(FolderGrant { path, write });
    folders.sort_by(|a, b| a.path.cmp(&b.path));
    validate_folders(ws, &folders)?;
    local.folders = folders;
    local.approved = None;
    Ok(())
}

pub(super) fn edit_permissions(cli: &Cli, ws: &mut Workspace, side: &str) -> Result<()> {
    use enderpin::sandbox::permissions::{Clipboard, FileAccess, GameDirectory, Local};
    ensure!(
        cli.interactive(),
        "permissions editor needs a terminal; use permissions show --json to inspect or edit enderpin.toml"
    );
    let mut manifest = ws.manifest.clone();
    let kind = manifest.target(side)?.side();
    let settings = manifest
        .target_mut(side)?
        .permissions
        .get_or_insert_with(Default::default);
    let mut local = Local::load(ws, side)?;
    eprintln!(
        "Editing {} permissions. All mods share these permissions. Cancel from the main menu discards unsaved changes.",
        side
    );
    loop {
        let mut items = vec![
            "Save and review",
            "Game permissions",
            "Read-only game folders",
            "External folders",
        ];
        if kind == Side::Client {
            items.push("Advanced desktop permissions");
            if settings.validate_for(std::env::consts::OS, true).is_err() {
                items.push("Reset unsupported desktop settings to defaults");
            }
        }
        items.extend(["Save without approving", "Cancel"]);
        let choice = Select::new()
            .with_prompt("Permissions")
            .items(&items)
            .default(1)
            .interact_opt()?;
        match choice.map(|index| items[index]) {
            None | Some("Cancel") => {
                return cli.emit(
                    &serde_json::json!({"updated": false}),
                    "Permissions editing cancelled; no changes saved",
                );
            }
            Some("Game permissions") => {
                let mut game_write = settings.files.game.writable();
                let mut switches = vec![
                    ("Network (internet, LAN, listening)", &mut settings.network),
                    ("Write to game folder", &mut game_write),
                ];
                if kind == Side::Client {
                    switches.push((
                        "Account authentication via host (even when game network is denied)",
                        &mut settings.account_authentication,
                    ));
                    if std::env::consts::OS != "windows" {
                        switches.push((
                            if cfg!(target_os = "linux") {
                                "Audio (includes recording via PulseAudio)"
                            } else {
                                "Audio"
                            },
                            &mut settings.audio,
                        ));
                    }
                }
                edit_switches(&mut switches)?;
                settings.files.game = if game_write {
                    FileAccess::ReadWrite
                } else {
                    FileAccess::ReadOnly
                };
                if !settings.audio && settings.microphone == Some(true) {
                    settings.microphone = None;
                }
            }
            Some("Read-only game folders") => {
                let folders = [
                    GameDirectory::Saves,
                    GameDirectory::Screenshots,
                    GameDirectory::Resourcepacks,
                    GameDirectory::Shaderpacks,
                    GameDirectory::Mods,
                    GameDirectory::Config,
                    GameDirectory::Logs,
                    GameDirectory::Plugins,
                    GameDirectory::World,
                ];
                if let Some(selected) = MultiSelect::new()
                    .with_prompt("Read-only folders — Space to toggle, Enter to keep")
                    .items(
                        folders
                            .iter()
                            .map(|folder| folder.name())
                            .collect::<Vec<_>>(),
                    )
                    .defaults(
                        &folders
                            .iter()
                            .map(|folder| settings.files.read_only.contains(folder))
                            .collect::<Vec<_>>(),
                    )
                    .interact_opt()?
                {
                    settings.files.read_only =
                        selected.into_iter().map(|index| folders[index]).collect();
                }
            }
            Some("External folders") => {
                let mut folders = vec!["Add external folder".to_owned()];
                folders.extend(local.folders.iter().map(|folder| {
                    format!(
                        "Remove {} ({})",
                        clean(&folder.path.display().to_string()),
                        if folder.write {
                            "read/write"
                        } else {
                            "read-only"
                        }
                    )
                }));
                if let Some(selected) = Select::new()
                    .with_prompt("External folders — Esc to return")
                    .items(&folders)
                    .default(0)
                    .interact_opt()?
                {
                    if selected == 0 {
                        let path: String = Input::new()
                            .with_prompt("Existing folder path (empty to cancel)")
                            .allow_empty(true)
                            .interact_text()?;
                        if !path.is_empty()
                            && let Some(access) = Select::new()
                                .with_prompt("Folder access")
                                .items(["Read-only", "Read/write"])
                                .default(0)
                                .interact_opt()?
                            && let Err(error) = allow_folder(
                                ws,
                                &mut local,
                                std::path::Path::new(&path),
                                access == 1,
                            )
                        {
                            eprintln!("{}", clean(&format!("{error:#}")));
                        }
                    } else {
                        local.folders.remove(selected - 1);
                    }
                }
            }
            Some("Advanced desktop permissions") => {
                let mut microphone = settings.microphone == Some(true);
                let mut clipboard = settings.clipboard_allowed();
                let mut switches = vec![
                    (
                        "Import selected files via host confirmation",
                        &mut settings.import_files,
                    ),
                    ("Open web links via host", &mut settings.open_links),
                    (
                        "Open game/approved folders and screenshots via host",
                        &mut settings.open_folders,
                    ),
                    ("Narrator via host", &mut settings.narrator),
                    ("Write skin cache", &mut settings.skin_cache),
                ];
                if std::env::consts::OS != "windows" {
                    switches.push(("Write graphics cache", &mut settings.graphics_cache));
                }
                if cfg!(target_os = "macos") {
                    switches.extend([
                        ("Desktop integration", &mut settings.desktop_integration),
                        ("Microphone (also needs audio)", &mut microphone),
                        ("Clipboard", &mut clipboard),
                    ]);
                }
                edit_switches(&mut switches)?;
                if cfg!(target_os = "macos") {
                    if microphone != (settings.microphone == Some(true)) {
                        settings.microphone = Some(microphone);
                    }
                    if clipboard != (settings.clipboard_allowed()) {
                        settings.clipboard = if clipboard {
                            Clipboard::ReadWrite
                        } else {
                            Clipboard::None
                        };
                    }
                }
                eprintln!(
                    "Only controls supported by this OS are shown. OS limitations also appear before approval."
                );
            }
            Some("Reset unsupported desktop settings to defaults") => {
                settings.reset_unsupported_desktop(std::env::consts::OS);
                eprintln!(
                    "Unsupported desktop settings reset. Review the permissions before approving."
                );
            }
            Some(action @ ("Save and review" | "Save without approving")) => {
                if let Err(error) = settings
                    .validate_for(std::env::consts::OS, kind == Side::Client)
                    .and_then(|_| {
                        enderpin::sandbox::permissions::validate_folders(ws, &local.folders)
                    })
                {
                    eprintln!("Cannot save: {}", clean(&format!("{error:#}")));
                    continue;
                }
                // Saving never grants access. A later review explicitly authorizes the new plan.
                local.approved = None;
                local.save(ws, side)?;
                ws.apply(
                    manifest,
                    ws.lockfile.clone(),
                    &[side],
                    SyncOptions {
                        locked: true,
                        offline: true,
                        lock_only: true,
                        ..Default::default()
                    },
                    |_| {},
                )?;
                eprintln!("Permissions saved; approval is pending.");
                if action == "Save and review" {
                    approve_permissions(cli, ws, side, None)?;
                    println!("Permissions approved");
                }
                return Ok(());
            }
            _ => unreachable!(),
        }
    }
}
