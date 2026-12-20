use std::{
    collections::BTreeMap,
    fs::{self, File},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

use crate::{
    model::{FORMAT, Lockfile, Manifest, game_directory, parse_ignores, validate_hash},
    registry::Modrinth,
    resolver,
    storage::{self, Cache, Change, Content},
};

#[derive(Default, Clone, Copy)]
pub struct SyncOptions {
    pub locked: bool,
    pub offline: bool,
    pub update: bool,
    pub restore: bool,
    pub no_ignore: bool,
    pub lock_only: bool,
    /// Prepare a demo runtime without requiring account authentication compatibility.
    pub demo: bool,
}

#[derive(Debug, Serialize)]
pub struct Progress {
    pub target: String,
    pub package: String,
    pub action: &'static str,
}

#[derive(Debug, Default, Serialize)]
pub struct SyncReport {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub unchanged: Vec<String>,
    pub targets: Vec<String>,
    pub lock_updated: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledFile {
    sha512: String,
    size: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct InstalledState {
    format: u32,
    files: BTreeMap<String, InstalledFile>,
    #[serde(default)]
    shared: BTreeMap<String, InstalledFile>,
}

/// Owns an exclusive advisory workspace lock through planning and commit.
pub struct Workspace {
    pub root: PathBuf,
    pub manifest: Manifest,
    pub lockfile: Lockfile,
    pub registry: Modrinth,
    pub(crate) cache: Cache,
    original_manifest: String,
    original_lock: Option<String>,
    _guard: File,
}

impl Workspace {
    pub(crate) fn shared_file_hashes(
        root: &Path,
        manifest: &Manifest,
        side: &str,
    ) -> Result<BTreeMap<String, String>> {
        let mut hashes = BTreeMap::new();
        // Include both current inputs and previously installed files awaiting removal.
        let state_path = format!(".enderpin/{}/state.toml", side);
        let state: Option<InstalledState> = storage::read_optional(root, &state_path)?
            .map(|text| toml::from_str(&text))
            .transpose()?;
        let mut paths: std::collections::BTreeSet<_> =
            shared_files(root, side, &manifest.target(side)?.file_groups)?
                .into_keys()
                .collect();
        if let Some(state) = state {
            ensure!(state.format == FORMAT, "unsupported installed state format");
            paths.extend(state.shared.into_keys());
        }
        for path in paths {
            storage::valid_destination(&path)?;
            ensure!(
                path.starts_with(&format!("{}/", game_directory(side))),
                "shared state contains a different target"
            );
            let file = storage::safe_path(root, &path)?;
            if file.try_exists()? {
                hashes.insert(path, storage::hash_file(&file)?.0);
            }
        }
        Ok(hashes)
    }

    pub fn prepare_runtime(
        &mut self,
        sides: &[&str],
        options: SyncOptions,
        update: bool,
        progress: impl FnMut(&str, &str),
    ) -> Result<BTreeMap<String, crate::runtime::PreparedRuntime>> {
        self.prepare_runtime_for(self.manifest.clone(), sides, options, update, progress)
    }

    /// Keep edits pending until downloads and planning succeed. apply commits
    /// the new manifest together with the lock and installed files.
    pub fn prepare_runtime_for(
        &mut self,
        manifest: Manifest,
        sides: &[&str],
        options: SyncOptions,
        update: bool,
        mut progress: impl FnMut(&str, &str),
    ) -> Result<BTreeMap<String, crate::runtime::PreparedRuntime>> {
        let mut prepared = BTreeMap::new();
        let lock = self.resolver().resolve(&manifest, sides, options, update)?;
        for &side in sides {
            let ready = crate::runtime::prepare(
                &lock.runtimes[side],
                manifest.target(side)?.side(),
                &self.cache,
                options.offline,
                |message| progress(side, message),
            )?;
            prepared.insert(side.into(), ready);
        }
        self.apply(manifest, lock, sides, options, |event| {
            progress(&event.target, &event.package)
        })?;
        Ok(prepared)
    }
    pub fn init(root: &Path, minecraft: String) -> Result<()> {
        Self::init_manifest(root, Manifest::new(minecraft)?, &["client", "server"])
    }

    pub fn init_quick(root: &Path, minecraft: String) -> Result<()> {
        Self::init_manifest(
            root,
            Self::quick_manifest(minecraft)?,
            &["client", "server"],
        )
    }

    pub fn quick_manifest(minecraft: String) -> Result<Manifest> {
        let mut manifest = Manifest::new(minecraft)?;
        for side in ["client", "server"] {
            manifest.target_mut(side)?.loader = "vanilla".into();
        }
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn init_manifest(root: &Path, manifest: Manifest, sides: &[&str]) -> Result<()> {
        manifest.validate()?;
        fs::create_dir_all(root)?;
        let root = root.canonicalize()?;
        let _guard = storage::operation_lock(&root)?;
        storage::recover(&root)?;
        ensure!(
            storage::read_optional(&root, "enderpin.toml")?.is_none(),
            "enderpin.toml already exists"
        );
        ensure!(
            storage::read_optional(&root, "enderpin.lock")?.is_none(),
            "enderpin.lock already exists"
        );
        for &side in sides {
            manifest.target(side)?;
            storage::directory(&root, &game_directory(side))?;
            storage::directory(&root, &format!("{side}/files"))?;
        }

        let mut lock = Lockfile::default();
        for &side in sides {
            manifest.target(side)?;
            if !manifest.requests(side)?.is_empty() {
                continue;
            }
            lock.targets.insert(
                side.into(),
                crate::model::TargetLock {
                    fingerprint: manifest.fingerprint(side)?,
                    minecraft: manifest.target(side)?.minecraft,
                    loader: manifest.target(side)?.loader.clone(),
                    requests: BTreeMap::new(),
                    packages: vec![],
                },
            );
        }
        let mut gitignore = storage::read_optional(&root, ".gitignore")?.unwrap_or_default();
        for pattern in ["/*/run/", "/.enderpin/", "/.enderpinignore"] {
            if !gitignore.lines().any(|line| line == pattern) {
                if !gitignore.is_empty() && !gitignore.ends_with('\n') {
                    gitignore.push('\n');
                }
                gitignore.push_str(pattern);
                gitignore.push('\n');
            }
        }
        storage::commit(
            &root,
            vec![
                Change {
                    path: "enderpin.toml".into(),
                    content: Content::Bytes(manifest.to_toml()?.into_bytes()),
                },
                Change {
                    path: "enderpin.lock".into(),
                    content: Content::Bytes(toml::to_string_pretty(&lock)?.into_bytes()),
                },
                Change {
                    path: ".gitignore".into(),
                    content: Content::Bytes(gitignore.into_bytes()),
                },
            ],
        )
    }
    pub fn save_manifest(&mut self, manifest: Manifest) -> Result<()> {
        manifest.validate()?;
        ensure!(
            storage::read_optional(&self.root, "enderpin.toml")?.as_deref()
                == Some(&self.original_manifest),
            "enderpin.toml changed while planning; retry"
        );
        let text = manifest.to_toml()?;
        storage::commit(
            &self.root,
            vec![Change {
                path: "enderpin.toml".into(),
                content: Content::Bytes(text.clone().into_bytes()),
            }],
        )?;
        self.original_manifest = text;
        self.manifest = manifest;
        Ok(())
    }
    pub fn ensure_layout(&self, names: &[&str]) -> Result<()> {
        for &name in names {
            let target = self.manifest.target(name)?;
            storage::directory(&self.root, &game_directory(name))?;
            storage::directory(&self.root, &format!("{name}/files"))?;
            for group in target.file_groups {
                storage::directory(&self.root, &format!("shared/{group}/files"))?;
            }
        }
        let mut ignore = storage::read_optional(&self.root, ".gitignore")?.unwrap_or_default();
        let old = ignore.clone();
        for pattern in ["/*/run/", "/.enderpin/", "/.enderpinignore"] {
            if !ignore.lines().any(|line| line == pattern) {
                if !ignore.is_empty() && !ignore.ends_with('\n') {
                    ignore.push('\n');
                }
                ignore.push_str(pattern);
                ignore.push('\n');
            }
        }
        if ignore != old {
            storage::commit(
                &self.root,
                vec![Change {
                    path: ".gitignore".into(),
                    content: Content::Bytes(ignore.into_bytes()),
                }],
            )?;
        }
        Ok(())
    }
    pub fn open(root: &Path, cache: &Path) -> Result<Self> {
        let root = root
            .canonicalize()
            .context("workspace does not exist; run enderpin init")?;
        let guard = storage::operation_lock(&root)?;
        storage::recover(&root)?;
        let original_manifest = storage::read_optional(&root, "enderpin.toml")?
            .context("enderpin.toml not found; run enderpin init")?;
        let manifest = Manifest::parse(&original_manifest)?;
        let original_lock = storage::read_optional(&root, "enderpin.lock")?;
        let lockfile: Lockfile = original_lock
            .as_deref()
            .map(toml::from_str)
            .transpose()
            .context("invalid enderpin.lock")?
            .unwrap_or_default();
        lockfile.validate()?;
        Ok(Self {
            root,
            manifest,
            lockfile,
            registry: Modrinth::default(),
            cache: Cache::open(cache)?,
            original_manifest,
            original_lock,
            _guard: guard,
        })
    }
    pub fn plan(
        &mut self,
        manifest: &Manifest,
        sides: &[&str],
        options: SyncOptions,
    ) -> Result<Lockfile> {
        self.resolver().plan(manifest, sides, options)
    }
    fn resolver(&mut self) -> LockResolver<'_> {
        LockResolver {
            lockfile: &self.lockfile,
            registry: &mut self.registry,
            cache: &self.cache,
        }
    }
    pub fn sync(
        &mut self,
        manifest: Manifest,
        sides: &[&str],
        options: SyncOptions,
        progress: impl FnMut(Progress),
    ) -> Result<SyncReport> {
        let lock = self.plan(&manifest, sides, options)?;
        self.apply(manifest, lock, sides, options, progress)
    }
    pub fn apply(
        &mut self,
        manifest: Manifest,
        lock: Lockfile,
        sides: &[&str],
        options: SyncOptions,
        mut progress: impl FnMut(Progress),
    ) -> Result<SyncReport> {
        let _targets = sides
            .iter()
            .map(|&side| storage::target_lock(&self.root, side))
            .collect::<Result<Vec<_>>>()?;
        manifest.validate()?;
        lock.validate()?;
        ensure!(
            storage::read_optional(&self.root, "enderpin.toml")?.as_deref()
                == Some(&self.original_manifest),
            "enderpin.toml changed while planning; retry"
        );
        ensure!(
            storage::read_optional(&self.root, "enderpin.lock")? == self.original_lock,
            "enderpin.lock changed while planning; retry"
        );
        let (mut report, mut changes) = plan_files(
            &self.root,
            &manifest,
            &lock,
            sides,
            options,
            Some(&self.cache),
            &mut progress,
        )?;
        // Preserve a user's TOML formatting/comments unless this operation edits its meaning.
        let manifest_text = if serde_json::to_vec(&manifest)? == serde_json::to_vec(&self.manifest)?
        {
            self.original_manifest.clone()
        } else {
            manifest.to_toml()?
        };
        let lock_text = toml::to_string_pretty(&lock)?;
        if manifest_text != self.original_manifest {
            changes.push(Change {
                path: "enderpin.toml".into(),
                content: Content::Bytes(manifest_text.clone().into_bytes()),
            });
        }
        if self.original_lock.as_deref() != Some(&lock_text) {
            report.lock_updated = true;
            changes.push(Change {
                path: "enderpin.lock".into(),
                content: Content::Bytes(lock_text.clone().into_bytes()),
            });
        }
        if !changes.is_empty() {
            storage::commit(&self.root, changes)?;
        }
        self.manifest = manifest;
        self.lockfile = lock;
        self.original_manifest = manifest_text;
        self.original_lock = Some(lock_text);
        Ok(report)
    }
}

struct LockResolver<'a> {
    lockfile: &'a Lockfile,
    registry: &'a mut Modrinth,
    cache: &'a Cache,
}
impl LockResolver<'_> {
    fn resolve(
        &mut self,
        manifest: &Manifest,
        sides: &[&str],
        options: SyncOptions,
        update: bool,
    ) -> Result<Lockfile> {
        manifest.validate()?;
        ensure!(!sides.is_empty(), "select at least one target");
        ensure!(
            !(options.locked && options.update),
            "locked and update cannot be combined"
        );
        // Demo only changes runtime inspection; planning and commit retain the shared permissions.
        let mut runtime_manifest = manifest.clone();
        for &side in sides {
            if options.demo {
                runtime_manifest
                    .target_mut(side)?
                    .permissions
                    .get_or_insert_with(Default::default)
                    .account_authentication = false;
            }
            crate::runtime::preflight(&runtime_manifest.target(side)?, None)?;
        }
        let mut lock = self.lockfile.clone();
        for &side in sides {
            manifest.target(side)?;
            let previous = lock.runtimes.get(side);
            if options.locked || options.offline {
                ensure!(!update, "cannot update runtimes with --locked or --offline");
                ensure!(
                    previous.is_some_and(|runtime| crate::runtime::RuntimeLock::fingerprint(
                        manifest, side
                    )
                    .is_ok_and(|fp| fp == runtime.fingerprint)),
                    "{} runtime is not locked or configuration changed; run enderpin sync --target {} first",
                    side,
                    side
                );
            }
            let runtime =
                crate::runtime::resolve(&runtime_manifest, side, previous, update, self.cache)?;
            lock.runtimes.insert(side.into(), runtime);
        }
        let packages = self.plan(manifest, sides, options)?;
        lock.targets = packages.targets;
        Ok(lock)
    }
    fn plan(
        &mut self,
        manifest: &Manifest,
        sides: &[&str],
        options: SyncOptions,
    ) -> Result<Lockfile> {
        manifest.validate()?;
        ensure!(!sides.is_empty(), "select at least one target");
        ensure!(
            !(options.locked && options.update),
            "locked and update cannot be combined"
        );
        let mut lock = self.lockfile.clone();
        for &side in sides {
            manifest.target(side)?;
            let fingerprint = manifest.fingerprint(side)?;
            let previous = self.lockfile.targets.get(side);
            let matches = previous.is_some_and(|old| old.fingerprint == fingerprint);
            if options.locked || options.offline {
                ensure!(
                    matches,
                    "{} configuration differs from the lock; run sync or lock without --locked/--offline",
                    side
                );
            }
            if matches && !options.update {
                continue;
            }
            ensure!(!options.offline, "cannot update in offline mode");
            let resolved = resolver::resolve(
                manifest,
                side,
                previous,
                options.update,
                self.registry,
                self.cache,
            )
            .with_context(|| format!("resolving {}", side))?;
            lock.targets.insert(side.into(), resolved);
        }
        lock.validate()?;
        Ok(lock)
    }
}

// Without an installation cache, only inspect the tree. No directories,
// transaction journals, or package downloads are needed to compare files.
fn plan_files(
    root: &Path,
    manifest: &Manifest,
    lock: &Lockfile,
    sides: &[&str],
    options: SyncOptions,
    cache: Option<&Cache>,
    mut progress: impl FnMut(Progress),
) -> Result<(SyncReport, Vec<Change>)> {
    let ignores = if options.no_ignore {
        String::new()
    } else {
        storage::read_optional(root, ".enderpinignore")?.unwrap_or_default()
    };
    let mut report = SyncReport {
        targets: sides.iter().map(|s| (*s).to_owned()).collect(),
        ..Default::default()
    };
    let mut changes = vec![];
    for &side in sides {
        manifest.target(side)?;
        let target = lock.targets.get(side).context("target is not locked")?;
        ensure!(
            target.fingerprint == manifest.fingerprint(side)?,
            "plan does not match {} configuration",
            side
        );
        let desired = target.effective(&parse_ignores(&ignores, side)?)?;
        if options.lock_only {
            continue;
        }
        if cache.is_some() {
            storage::directory(root, &game_directory(side))?;
        }
        let state_path = format!(".enderpin/{}/state.toml", side);
        let old: InstalledState = storage::read_optional(root, &state_path)?
            .map(|s| toml::from_str(&s))
            .transpose()
            .context("invalid installed state")?
            .unwrap_or(InstalledState {
                format: FORMAT,
                files: BTreeMap::new(),
                shared: BTreeMap::new(),
            });
        ensure!(old.format == FORMAT, "unsupported installed state format");
        let mut actual = BTreeMap::new();
        for (path, record) in &old.files {
            storage::valid_destination(path)?;
            ensure!(
                path.starts_with(&format!("{}/", game_directory(side))),
                "installed state contains a different target"
            );
            validate_hash(&record.sha512)?;
            let file = storage::safe_path(root, path)?;
            if file.try_exists()? {
                let hash = storage::hash_file(&file)?;
                ensure!(
                    options.restore || hash == (record.sha512.clone(), record.size),
                    "managed file was modified: {path}; use restore explicitly to discard local changes"
                );
                actual.insert(path.clone(), hash);
            }
        }
        let mut state = InstalledState {
            format: FORMAT,
            files: BTreeMap::new(),
            shared: BTreeMap::new(),
        };
        let shared = shared_files(root, side, &manifest.target(side)?.file_groups)?;
        for package in &desired {
            let path = package.relative_path(side);
            ensure!(
                !shared
                    .keys()
                    .chain(old.shared.keys())
                    .any(|shared| paths_overlap(shared, &path)),
                "shared file collides with a managed package: {}",
                package.relative_path(side)
            );
        }
        state.shared = sync_shared(
            root,
            side,
            &old.shared,
            &old.files,
            shared,
            options.restore,
            &mut changes,
            &mut report,
        )?;
        // Preflight the complete target before acquiring any files for it.
        for p in &desired {
            let path = p.relative_path(side);
            let exists = storage::safe_path(root, &path)?.try_exists()?;
            ensure!(
                !exists || old.files.contains_key(&path),
                "unmanaged filename collision: {path}"
            );
        }
        for p in desired {
            let path = p.relative_path(side);
            if actual.get(&path) == Some(&(p.sha512.clone(), p.size)) {
                report.unchanged.push(path.clone());
            } else {
                if let Some(cache) = cache {
                    progress(Progress {
                        target: side.into(),
                        package: p.name.clone(),
                        action: "acquire",
                    });
                    let cached = cache
                        .acquire(&p, options.offline)
                        .with_context(|| format!("acquiring {}", p.name))?;
                    changes.push(Change {
                        path: path.clone(),
                        content: Content::File {
                            path: cached,
                            sha512: p.sha512.clone(),
                        },
                    });
                }
                report.added.push(path.clone());
            }
            state.files.insert(
                path,
                InstalledFile {
                    sha512: p.sha512,
                    size: p.size,
                },
            );
        }
        for path in old.files.keys() {
            if !state.files.contains_key(path) && actual.contains_key(path) {
                changes.push(Change {
                    path: path.clone(),
                    content: Content::Delete,
                });
                report.removed.push(path.clone());
            }
        }
        let new_state = toml::to_string_pretty(&state)?;
        if storage::read_optional(root, &state_path)?.as_deref() != Some(&new_state) {
            changes.push(Change {
                path: state_path,
                content: Content::Bytes(new_state.into_bytes()),
            });
        }
    }
    Ok((report, changes))
}

#[derive(Serialize)]
pub struct SyncPreview {
    pub dry_run: bool,
    pub targets: Vec<String>,
    pub added: Vec<String>,
    pub modified: Vec<String>,
    pub removed: Vec<String>,
    pub unchanged: Vec<String>,
    pub runtime_changes: Vec<String>,
    pub package_lock_changes: Vec<String>,
    pub state_changes: Vec<String>,
    pub lock_updated: bool,
}

/// Resolve against a disposable cache. Never open a writable Workspace or recover
/// a transaction during preview. This is a snapshot, not a reservation.
pub fn preview_sync(
    root: &Path,
    manifest: &Manifest,
    previous: &Lockfile,
    sides: &[&str],
    options: SyncOptions,
) -> Result<SyncPreview> {
    ensure!(
        !storage::safe_path(root, ".enderpin/transaction")?.try_exists()?,
        "pending transaction; run sync to recover before previewing"
    );
    let scratch = tempfile::tempdir()?;
    let cache = Cache::open(scratch.path())?;
    let mut registry = Modrinth::default();
    let lock = LockResolver {
        lockfile: previous,
        registry: &mut registry,
        cache: &cache,
    }
    .resolve(manifest, sides, options, false)?;
    lock.validate()?;
    let (report, changes) = plan_files(root, manifest, &lock, sides, options, None, |_| {})?;
    let mut added = vec![];
    let mut modified = vec![];
    for path in report.added {
        if storage::safe_path(root, &path)?.try_exists()? {
            modified.push(path);
        } else {
            added.push(path);
        }
    }
    let mut runtime_changes = vec![];
    let mut package_lock_changes = vec![];
    for &name in sides {
        if serde_json::to_vec(&previous.runtimes.get(name))?
            != serde_json::to_vec(&lock.runtimes.get(name))?
        {
            runtime_changes.push(name.to_owned());
        }
        if serde_json::to_vec(&previous.targets.get(name))?
            != serde_json::to_vec(&lock.targets.get(name))?
        {
            package_lock_changes.push(name.to_owned());
        }
    }
    let state_changes = changes
        .into_iter()
        .filter(|c| matches!(c.content, Content::Bytes(_)))
        .map(|c| c.path)
        .collect();
    Ok(SyncPreview {
        dry_run: true,
        targets: report.targets,
        added,
        modified,
        removed: report.removed,
        unchanged: report.unchanged,
        runtime_changes,
        package_lock_changes,
        state_changes,
        lock_updated: storage::read_optional(root, "enderpin.lock")?.as_deref()
            != Some(&toml::to_string_pretty(&lock)?),
    })
}

/// Previously installed inputs that are no longer managed. A local edit blocks deletion.
pub fn pending_removals(
    root: &Path,
    name: &str,
    inputs: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, bool>> {
    let mut removed = BTreeMap::new();
    if let Some(text) = storage::read_optional(root, &format!(".enderpin/{name}/state.toml"))? {
        let state: InstalledState = toml::from_str(&text)?;
        ensure!(state.format == FORMAT, "unsupported installed state format");
        for (path, record) in state.shared {
            storage::valid_destination(&path)?;
            ensure!(
                path.starts_with(&format!("{}/", game_directory(name))),
                "shared state contains a different target"
            );
            validate_hash(&record.sha512)?;
            let file = storage::safe_path(root, &path)?;
            if !inputs.contains_key(&path) && file.try_exists()? {
                removed.insert(
                    path,
                    storage::hash_file(&file)? != (record.sha512, record.size),
                );
            }
        }
    }
    Ok(removed)
}

/// Inspect the same file selection used by sync without exposing file contents or hashes.
pub fn shared_file_inputs(
    root: &Path,
    name: &str,
    groups: &[String],
) -> Result<BTreeMap<String, String>> {
    shared_files(root, name, groups)?
        .into_iter()
        .map(|(destination, (source, _))| {
            Ok((
                destination,
                source
                    .strip_prefix(root)?
                    .to_string_lossy()
                    .replace('\\', "/"),
            ))
        })
        .collect()
}

/// Shared inputs are copied, never linked into the writable game directory.
fn shared_files(
    root: &Path,
    side: &str,
    groups: &[String],
) -> Result<BTreeMap<String, (PathBuf, InstalledFile)>> {
    fn visit(
        root: &Path,
        source: &str,
        destination: &str,
        files: &mut BTreeMap<String, (PathBuf, InstalledFile)>,
    ) -> Result<()> {
        let directory = storage::safe_path(root, source)?;
        if !directory.try_exists()? {
            return Ok(());
        }
        for entry in fs::read_dir(directory)? {
            let name = entry?
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("non-UTF8 shared filename"))?;
            let source = format!("{source}/{name}");
            let destination = format!("{destination}/{name}");
            let path = storage::safe_path(root, &source)?;
            if path.is_dir() {
                visit(root, &source, &destination, files)?;
            } else {
                storage::valid_destination(&destination)?;
                let (sha512, size) = storage::hash_file(&path)?;
                files.insert(destination, (path, InstalledFile { sha512, size }));
            }
        }
        Ok(())
    }
    let mut files: BTreeMap<String, (PathBuf, InstalledFile)> = BTreeMap::new();
    for group in groups {
        crate::model::target_name(group)?;
        let mut shared = BTreeMap::new();
        visit(
            root,
            &format!("shared/{group}/files"),
            &game_directory(side),
            &mut shared,
        )?;
        for (path, value) in shared {
            if let Some(previous) = files.get(&path) {
                ensure!(previous.1 == value.1, "conflicting file groups: {path}");
            }
            files.insert(path, value);
        }
    }
    visit(
        root,
        &format!("{side}/files"),
        &game_directory(side),
        &mut files,
    )?;
    // Reject ambiguous trees before a transaction, also on case-sensitive hosts.
    let mut names = std::collections::BTreeSet::new();
    for path in files.keys() {
        ensure!(
            names.insert(path.to_lowercase()),
            "shared paths differ only by case: {path}"
        );
    }
    for path in &names {
        for (index, _) in path.match_indices('/') {
            ensure!(
                !names.contains(&path[..index]),
                "shared file/directory collision: {path}"
            );
        }
    }
    Ok(files)
}

#[allow(clippy::too_many_arguments)]
fn sync_shared(
    root: &Path,
    side: &str,
    old: &BTreeMap<String, InstalledFile>,
    packages: &BTreeMap<String, InstalledFile>,
    desired: BTreeMap<String, (PathBuf, InstalledFile)>,
    restore: bool,
    changes: &mut Vec<Change>,
    report: &mut SyncReport,
) -> Result<BTreeMap<String, InstalledFile>> {
    for (path, record) in old {
        storage::valid_destination(path)?;
        ensure!(
            path.starts_with(&format!("{}/", game_directory(side))),
            "shared state contains a different target"
        );
        validate_hash(&record.sha512)?;
    }
    let paths: std::collections::BTreeSet<_> = old.keys().chain(desired.keys()).collect();
    for path in paths {
        storage::valid_destination(path)?;
        ensure!(
            path.starts_with(&format!("{}/", game_directory(side))),
            "shared state contains a different target"
        );
        ensure!(
            !packages.keys().any(|package| paths_overlap(package, path)),
            "shared file collides with a managed package: {path}"
        );
        let file = storage::safe_path(root, path)?;
        let actual = if file.try_exists()? {
            let (sha512, size) = storage::hash_file(&file)?;
            Some(InstalledFile { sha512, size })
        } else {
            None
        };
        let previous = old.get(path);
        if let Some(previous) = previous {
            validate_hash(&previous.sha512)?;
        }
        ensure!(
            previous.is_some() || actual.is_none(),
            "unmanaged filename collision: {path}"
        );
        let next = desired.get(path).map(|(_, record)| record);
        if actual.as_ref() == next || (!restore && previous == next) {
            report.unchanged.push(path.clone());
            continue;
        }
        ensure!(
            restore || actual.as_ref() == previous,
            "shared file conflict: {path}; copy the local edit back to files/, resolve it manually, or use restore to discard it"
        );
        let content = if let Some((source, record)) = desired.get(path) {
            report.added.push(path.clone());
            Content::File {
                path: source.clone(),
                sha512: record.sha512.clone(),
            }
        } else {
            report.removed.push(path.clone());
            Content::Delete
        };
        changes.push(Change {
            path: path.clone(),
            content,
        });
    }
    Ok(desired
        .into_iter()
        .map(|(path, (_, record))| (path, record))
        .collect())
}

fn paths_overlap(a: &str, b: &str) -> bool {
    let a = a.to_lowercase();
    let b = b.to_lowercase();
    a == b || a.starts_with(&format!("{b}/")) || b.starts_with(&format!("{a}/"))
}

#[cfg(test)]
fn test_quick_manifest(version: String) -> anyhow::Result<crate::Manifest> {
    let mut m = test_manifest(version)?;
    for entry in m.targets.values_mut() {
        entry.loader = "vanilla".into();
    }
    Ok(m)
}

#[cfg(test)]
fn test_manifest(version: String) -> anyhow::Result<crate::Manifest> {
    let mut m = crate::Manifest::new(version)?;
    m.groups.insert("common".into(), Default::default());
    for entry in m.targets.values_mut() {
        entry.groups = Some(vec!["common".into()]);
        entry.file_groups = Some(vec!["common".into()]);
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn initial_mod_requests_must_be_resolved_before_locking() -> Result<()> {
        let root = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        let mut manifest = test_quick_manifest("1.21.1".into())?;
        manifest.target_mut("client")?.loader = "fabric".into();
        manifest
            .target_mut("client")?
            .packages
            .insert("example".into(), Package::modrinth("example", Kind::Mod));
        Workspace::init_manifest(root.path(), manifest, &["client", "server"])?;
        let mut ws = Workspace::open(root.path(), cache.path())?;
        assert!(!ws.lockfile.targets.contains_key("client"));
        assert!(ws.lockfile.targets.contains_key("server"));
        let manifest = ws.manifest.clone();
        assert!(
            ws.plan(
                &manifest,
                &["client"],
                SyncOptions {
                    locked: true,
                    ..Default::default()
                }
            )
            .is_err()
        );
        Ok(())
    }
    #[test]
    fn sync_creates_game_directories_from_shared_config() -> Result<()> {
        let origin = tempfile::tempdir()?;
        let clone = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        Workspace::init_quick(origin.path(), "26.2".into())?;
        for file in ["enderpin.toml", "enderpin.lock"] {
            fs::copy(origin.path().join(file), clone.path().join(file))?;
        }
        let mut ws = Workspace::open(clone.path(), cache.path())?;
        for side in ["client", "server"] {
            ws.sync(
                ws.manifest.clone(),
                &[side],
                SyncOptions {
                    locked: true,
                    offline: true,
                    ..Default::default()
                },
                |_| (),
            )?;
            assert!(
                clone
                    .path()
                    .join(crate::model::game_directory(side))
                    .is_dir()
            );
        }
        assert!(!clone.path().join(".enderpin/client/game").exists());
        assert!(!clone.path().join(".enderpin/server/game").exists());
        Ok(())
    }
    #[test]
    fn running_target_blocks_its_sync_but_not_the_other_target() -> Result<()> {
        let root = tempfile::tempdir()?;
        let cache = tempfile::tempdir()?;
        Workspace::init(root.path(), "1.21.1".into())?;
        assert!(root.path().join("client/run").is_dir());
        assert!(root.path().join("server/run").is_dir());
        assert!(!root.path().join(".enderpin/client/game").exists());
        let mut ws = Workspace::open(root.path(), cache.path())?;
        let running = storage::target_lock(&ws.root, "server")?;
        let options = SyncOptions {
            locked: true,
            offline: true,
            ..Default::default()
        };
        assert!(
            ws.sync(ws.manifest.clone(), &["server"], options, |_| ())
                .is_err()
        );
        ws.sync(ws.manifest.clone(), &["client"], options, |_| ())?;
        drop(running);
        ws.sync(ws.manifest.clone(), &["server"], options, |_| ())?;
        Ok(())
    }
    use crate::model::{Kind, LockedPackage, Package};
    #[test]
    fn locked_restore_ignore_and_unmanaged_files() -> Result<()> {
        let root = tempfile::tempdir()?;
        let cache_dir = tempfile::tempdir()?;
        Workspace::init_manifest(
            root.path(),
            test_manifest("1.21.1".into())?,
            &["client", "server"],
        )?;
        let cache = Cache::open(cache_dir.path())?;
        let hash = cache.seed(b"test artifact")?;
        let mut ws = Workspace::open(root.path(), cache_dir.path())?;
        let mut manifest = ws.manifest.clone();
        let mut package = Package::modrinth("example", Kind::Mod);
        package.modrinth = None;
        package.url = Some("https://example.org/example.jar".into());
        manifest
            .groups
            .get_mut("common")
            .expect("fixture group")
            .packages
            .insert("example".into(), package);
        let mut lock = ws.lockfile.clone();
        for side in ["client", "server"] {
            let target = lock.targets.get_mut(side).context("missing target")?;
            target.fingerprint = manifest.fingerprint(side)?;
            target.requests = manifest.requests(side)?;
            target.packages = vec![LockedPackage {
                key: "url:example".into(),
                name: "example".into(),
                kind: Kind::Mod,
                project: None,
                version: None,
                version_number: None,
                url: "https://example.org/example.jar".into(),
                filename: "example.jar".into(),
                sha512: hash.clone(),
                size: 13,
                default_sides: crate::Side::ALL.to_vec(),
                roots: vec!["example".into()],
                required: vec![],
                incompatible: vec![],
                optional: vec![],
            }];
        }
        let options = SyncOptions {
            offline: true,
            ..Default::default()
        };
        ws.apply(
            manifest.clone(),
            lock,
            &["client", "server"],
            options,
            |_| (),
        )?;
        storage::directory(root.path(), "shared/common/files/mods")?;
        for name in ["example.jar", "EXAMPLE.jar"] {
            let shared = root.path().join("shared/common/files/mods").join(name);
            fs::write(&shared, b"shared jar")?;
            let error = ws
                .sync(manifest.clone(), &["client", "server"], options, |_| ())
                .expect_err("shared files must not shadow managed packages");
            assert!(
                error
                    .to_string()
                    .contains("collides with a managed package")
            );
            fs::remove_file(shared)?;
        }
        let client = root.path().join("client/run/mods/example.jar");
        let server = root.path().join("server/run/mods/example.jar");
        let mut wrong_target: InstalledState = toml::from_str(&fs::read_to_string(
            root.path().join(".enderpin/client/state.toml"),
        )?)?;
        let original_state = toml::to_string(&wrong_target)?;
        let record = wrong_target
            .files
            .remove("client/run/mods/example.jar")
            .context("missing client state")?;
        wrong_target
            .files
            .insert("server/run/mods/example.jar".into(), record);
        fs::write(
            root.path().join(".enderpin/client/state.toml"),
            toml::to_string(&wrong_target)?,
        )?;
        assert!(
            ws.sync(manifest.clone(), &["client"], options, |_| ())
                .is_err()
        );
        assert_eq!(fs::read(&server)?, b"test artifact");
        fs::write(
            root.path().join(".enderpin/client/state.toml"),
            original_state,
        )?;
        fs::write(&client, b"manual edit")?;
        let locked = SyncOptions {
            locked: true,
            offline: true,
            ..Default::default()
        };
        assert!(
            ws.sync(manifest.clone(), &["client"], locked, |_| ())
                .is_err()
        );
        ws.sync(
            manifest.clone(),
            &["client"],
            SyncOptions {
                restore: true,
                ..locked
            },
            |_| (),
        )?;
        assert_eq!(fs::read(&client)?, b"test artifact");
        fs::write(root.path().join(".enderpinignore"), "client:example\n")?;
        ws.sync(manifest.clone(), &["client"], locked, |_| ())?;
        assert!(!client.exists());
        assert!(server.exists());
        ws.sync(
            manifest,
            &["client"],
            SyncOptions {
                no_ignore: true,
                ..locked
            },
            |_| (),
        )?;
        assert!(client.exists());
        let before = fs::read(root.path().join("enderpin.lock"))?;
        let mut edited = ws.manifest.clone();
        edited.minecraft = "1.20.1".into();
        assert!(ws.sync(edited, &["client"], locked, |_| ()).is_err());
        assert_eq!(fs::read(root.path().join("enderpin.lock"))?, before);
        Ok(())
    }
}
