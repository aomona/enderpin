use super::*;

impl SyncArgs {
    pub(super) fn sync_options(&self) -> SyncOptions {
        SyncOptions {
            locked: self.locked,
            offline: self.offline,
            no_ignore: self.no_ignore,
            ..Default::default()
        }
    }
}

pub(super) fn preview(cli: &Cli, args: &SyncArgs) -> Result<()> {
    let (root, manifest, lock) = read_snapshot(cli)?;
    let names = cli.targets(&manifest)?;
    let targets: Vec<_> = names.iter().map(String::as_str).collect();
    let plan =
        enderpin::workspace::preview_sync(&root, &manifest, &lock, &targets, args.sync_options())?;
    let mut lines = vec![format!(
        "Dry run: {} (no changes applied)",
        names.join(", ")
    )];
    for (label, items) in [
        ("Runtime lock", &plan.runtime_changes),
        ("Package lock", &plan.package_lock_changes),
        ("State", &plan.state_changes),
    ] {
        if !items.is_empty() {
            lines.push(format!("{label}: {}", clean(&items.join(", "))));
        }
    }
    if plan.lock_updated {
        lines.push("~ enderpin.lock".into());
    }
    for (marker, paths) in [
        ("+", &plan.added),
        ("~", &plan.modified),
        ("-", &plan.removed),
    ] {
        for path in paths {
            lines.push(format!("{marker} {}", clean(path)));
        }
    }
    lines.push(format!(
        "{} added, {} modified, {} removed, {} unchanged",
        plan.added.len(),
        plan.modified.len(),
        plan.removed.len(),
        plan.unchanged.len()
    ));
    cli.emit(&plan, lines.join("\n"))
}
