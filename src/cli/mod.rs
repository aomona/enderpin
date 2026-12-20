use std::{
    collections::BTreeMap,
    io::{self, IsTerminal},
    path::PathBuf,
};

use anyhow::{Context, Result, bail, ensure};
use clap::{Args, Parser, Subcommand, ValueEnum};
use dialoguer::{Confirm, FuzzySelect, Input, MultiSelect, Select};
use enderpin::{
    Kind, Manifest, Package, Side, SyncOptions, Workspace,
    model::{Lockfile, hash_bytes, identifier},
    storage::Cache,
};
use serde::Serialize;

mod permissions;
use permissions::{allow_folder, approve_permissions, edit_permissions, permission_text};
mod packages;
mod picker;
use packages::{add, apply};
mod init;
use init::{choose, init};
mod diff;
use diff::show_diff;
mod status;
use status::show_status;
mod target;
use target::{target_add, target_list};
mod dispatch;
mod sync;
use dispatch::run;
#[derive(Parser)]
#[command(
    version,
    about = "Reproducible Minecraft client and server workspaces",
    help_template = "{about-with-newline}\n{usage-heading} {usage}\n\nGetting started:\n  init         Create a workspace and download Minecraft, Java and packages\n  target       List or add client, server and proxy targets in a workspace\n\nEveryday:\n  status       Show workspace health, lock states and approval status\n  diff         Compare lockfiles or managed files/ against run/ (text or Markdown)\n  add          Add a package and synchronize\n  remove       Remove a package and synchronize\n  search       Find packages on Modrinth\n  list         Show locked packages\n  sync         Prepare runtimes, packages and shared files without updating pins\n  run          Run a locked client or server\n  update       Update runtimes and Modrinth packages\n\nSettings & authentication:\n  permissions  Review, edit and approve game permissions\n  login        Sign in with Microsoft\n  logout       Remove this CLI's saved credential\n\nAutomation & recovery:\n  wrapper      Generate repository launchers pinned to an Enderpin release\n  config       Inspect resolved configuration as versioned JSON\n  lock         Resolve packages without installing files\n  restore      Restore managed files, discarding local changes\n  help         Show command help\n\nOptions:\n{options}\n\nExamples:\n  enderpin init my-world --loader fabric\n  cd my-world\n  enderpin add sodium\n  enderpin status\n  enderpin login\n  enderpin run\n\nUse enderpin <COMMAND> --help for options and examples.\n"
)]
struct Cli {
    /// Workspace directory (default: current directory).
    #[arg(short = 'C', long, global = true, value_name = "DIRECTORY")]
    directory: Option<PathBuf>,
    /// Shared download cache directory.
    #[arg(long, global = true, value_name = "DIRECTORY")]
    cache_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

fn single_target(name: &str) -> Result<String, String> {
    enderpin::model::target_name(name).map_err(|e| e.to_string())?;
    Ok(name.into())
}
fn target_selection(name: &str) -> Result<String, String> {
    if name == "all" {
        Ok(name.into())
    } else {
        single_target(name)
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum Scope {
    Client,
    Server,
    All,
}
impl Scope {
    fn sides(self) -> Vec<Side> {
        match self {
            Self::Client => vec![Side::Client],
            Self::Server => vec![Side::Server],
            Self::All => Side::ALL.to_vec(),
        }
    }
}

#[derive(Args)]
struct Selection {
    /// Target name; all selects every declared target (defaults to client or sole target).
    #[arg(long, value_parser = target_selection)]
    target: Option<String>,
    /// Emit machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct SingleSelection {
    /// Operate on one named target (defaults to client or sole target).
    #[arg(long, global = true, value_parser = single_target)]
    target: Option<String>,
    /// Emit machine-readable JSON.
    #[arg(long, global = true)]
    json: bool,
}

#[derive(Args)]
struct Prompts {
    /// Disable prompts; supply required choices as options.
    #[arg(long)]
    no_interactive: bool,
    /// Accept setup/default dependency choices; never approve game permissions.
    #[arg(short, long)]
    yes: bool,
}

#[derive(Args)]
#[command(
    after_help = "Examples:\n  enderpin init my-world\n  enderpin init my-server --target server --minecraft 1.21.1 --loader paper --no-interactive\n  enderpin init --minecraft 1.21.1 --loader fabric --loader-version 0.19.5 --mods sodium --no-interactive"
)]
struct Init {
    /// New workspace directory (default: current directory).
    #[arg(value_name = "DIRECTORY")]
    path: Option<PathBuf>,
    #[arg(long, value_parser = target_selection, default_value = "client")]
    target: String,
    /// Execution kind when creating a named target.
    #[arg(long = "type", value_enum)]
    kind: Option<enderpin::model::TargetType>,
    /// Minecraft version; prompts when omitted.
    #[arg(long, value_name = "VERSION")]
    minecraft: Option<String>,
    /// Runtime type; Paper and Velocity require --target server.
    #[arg(long, value_parser = ["vanilla", "fabric", "paper", "velocity"])]
    loader: Option<String>,
    /// Exact loader version/build (required for Velocity); otherwise resolve once and pin.
    #[arg(
        long,
        value_name = "VERSION",
        requires = "loader",
        required_if_eq("loader", "velocity")
    )]
    loader_version: Option<String>,
    /// Fabric Modrinth IDs/slugs, separated by commas; includes required dependencies.
    #[arg(long, value_delimiter = ',')]
    mods: Vec<String>,
    #[command(flatten)]
    prompts: Prompts,
}

#[derive(Subcommand)]
enum Command {
    /// Inspect effective configuration without downloads or workspace changes.
    Config {
        #[command(subcommand)]
        action: ConfigCommand,
    },
    /// Compare lockfiles for PR review, or compare managed files/ against run/.
    #[command(
        after_help = "Examples:\n  enderpin diff\n  enderpin diff --target survival\n  enderpin diff --from old.lock --format markdown\n  enderpin diff --from old.lock --json"
    )]
    Diff {
        /// Target name; defaults to all declared targets.
        #[arg(long, value_parser = target_selection)]
        target: Option<String>,
        /// Compare an older enderpin.lock against the current workspace lockfile.
        #[arg(long, value_name = "LOCKFILE")]
        from: Option<PathBuf>,
        /// Output format (text or markdown for GitHub PR/summary comments).
        #[arg(long, value_enum, default_value = "text")]
        format: DiffFormat,
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show workspace health, lock states, approval status and next steps without downloads.
    #[command(
        after_help = "Examples:\n  enderpin status\n  enderpin status --target survival\n  enderpin status --json"
    )]
    Status {
        /// Target name; defaults to all declared targets.
        #[arg(long, value_parser = target_selection)]
        target: Option<String>,
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// List or add named targets in an existing workspace.
    #[command(
        after_help = "Examples:\n  enderpin target list\n  enderpin target add survival --type server --loader fabric --memory-mib 4096\n  enderpin target add creative --profile backend --no-sync"
    )]
    Target {
        #[command(subcommand)]
        action: TargetCommand,
    },
    /// Create or initialize targets and native settings; does not start a game session or approve it.
    Init(Init),
    /// Generate repository launchers pinned to a verified GitHub release.
    Wrapper {
        /// Enderpin release version (default: latest stable, resolved only when generating).
        #[arg(long, value_name = "VERSION")]
        version: Option<String>,
        /// Replace all three existing wrapper files.
        #[arg(long)]
        force: bool,
    },
    /// Edit permissions, inspect a plan or approve its exact fingerprint.
    #[command(
        after_help = "Examples:\n  enderpin permissions\n  enderpin permissions show --target server --json\n  enderpin permissions approve --target server <FINGERPRINT>"
    )]
    Permissions {
        #[command(flatten)]
        selection: SingleSelection,
        /// Disable interactive editing and approval prompts.
        #[arg(long, global = true)]
        no_interactive: bool,
        #[command(subcommand)]
        action: Option<PermissionCommand>,
    },
    /// Sign in using Microsoft's default public-client application or your own.
    Login {
        #[arg(long, default_value = "f8d68570-e721-4aba-9c3e-1052d41e431a")]
        client_id: String,
    },
    /// Remove this CLI's credential from the OS credential store.
    Logout,
    /// Run a pinned target in the OS sandbox, downloading missing locked files as needed.
    #[command(
        after_help = "Examples:\n  enderpin run\n  enderpin run --target server --accept-eula --memory 1024\n  enderpin run --offline --demo\n  enderpin run --target server --jvm-arg -XX:+UseZGC\n\nRun never updates pinned versions. Change configuration with sync, or versions with update.\nPermission approval is always explicit; --offline controls downloads, --no-network controls the game."
    )]
    Run {
        /// Target name (defaults to client or sole target).
        #[arg(long, value_parser = single_target)]
        target: Option<String>,
        /// Disable interactive permission approval.
        #[arg(long)]
        no_interactive: bool,
        /// Server only: ignore terminal input; stop gracefully on SIGTERM or Ctrl-C.
        #[arg(long)]
        service: bool,
        /// Server only: override the port for this run (Velocity uses velocity.toml).
        #[arg(long, value_parser = clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
        /// Vanilla only: run without OS sandbox isolation.
        #[arg(long, conflicts_with = "no_network")]
        no_sandbox: bool,
        /// Use only locked files already available in the local cache.
        #[arg(long)]
        offline: bool,
        /// Deny game network access for this run.
        #[arg(long)]
        no_network: bool,
        /// Server only: explicitly accept https://aka.ms/MinecraftEULA.
        #[arg(long)]
        accept_eula: bool,
        /// Maximum Java heap in MiB.
        #[arg(long, value_parser = clap::value_parser!(u32).range(256..=1_048_576), value_name = "MIB")]
        memory: Option<u32>,
        /// Client only: run the official demo without an account (no multiplayer).
        #[arg(long, conflicts_with = "connect")]
        demo: bool,
        /// Client only: join a server (requires authentication and Quick Play support).
        #[arg(long, conflicts_with = "no_network")]
        connect: Option<String>,
        /// Extra JVM option for this run only (repeatable; -XX: options and -D properties).
        #[arg(long = "jvm-arg", value_name = "ARG", allow_hyphen_values = true, value_parser = jvm_arg)]
        jvm_args: Vec<String>,
    },
    /// Add a Modrinth project or a public HTTPS file URL and synchronize packages.
    #[command(
        after_help = "Examples:\n  enderpin add sodium\n  enderpin add lithium --group common\n  enderpin add lithium --target all\n  enderpin add https://example.com/pack.zip --kind resourcepack --name my-pack"
    )]
    Add {
        #[command(flatten)]
        selection: Selection,
        /// Add into [groups.<GROUP>.packages] instead of individual targets.
        #[arg(long, value_parser = single_target, conflicts_with = "target")]
        group: Option<String>,
        #[command(flatten)]
        prompts: Prompts,
        #[command(flatten)]
        package: PackageArgs,
    },
    /// Remove a direct package; retain dependencies still needed by other packages.
    Remove {
        name: String,
        #[command(flatten)]
        selection: Selection,
    },
    /// Search Modrinth; choose and install a result in a terminal.
    Search {
        #[arg(default_value = "")]
        query: String,
        #[command(flatten)]
        selection: SingleSelection,
        #[command(flatten)]
        prompts: Prompts,
        #[arg(long, value_enum, default_value = "mod")]
        kind: Kind,
        #[arg(long, default_value_t = 0)]
        offset: u64,
    },
    /// Prepare Minecraft, Java, packages and shared files, preserving pinned versions.
    #[command(
        after_help = "Examples:\n  enderpin sync --target all --dry-run\n  enderpin sync --target all\n  enderpin sync --target server --locked\n  enderpin sync --locked --offline\n\n--locked requires matching package and runtime locks. --offline also requires cached downloads.\nUse update to select newer versions; sync only resolves new or changed configuration."
    )]
    Sync {
        #[command(flatten)]
        selection: Selection,
        #[command(flatten)]
        options: SyncArgs,
    },
    /// Resolve and save package locks without installing files or preparing runtimes.
    Lock {
        #[command(flatten)]
        selection: Selection,
        #[arg(long)]
        offline: bool,
    },
    /// Update runtimes and Modrinth packages; explicit loader versions and URL pins stay fixed.
    Update {
        #[command(flatten)]
        selection: Selection,
    },
    /// Discard local changes to managed files and restore their locked/shared contents.
    Restore {
        #[command(flatten)]
        selection: Selection,
        #[arg(long)]
        offline: bool,
        /// Ignore local package exclusions in .enderpinignore.
        #[arg(long)]
        no_ignore: bool,
    },
    /// Show locked packages and whether each target's package lock matches its configuration.
    List {
        #[command(flatten)]
        selection: Selection,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum DiffFormat {
    Text,
    Markdown,
}

#[derive(Subcommand)]
enum TargetCommand {
    /// Show declared targets, profiles, loaders and memory settings.
    List {
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Add a new named target to enderpin.toml and prepare its layout.
    Add {
        /// New target name (lowercase ASCII letters, digits, '-' or '_').
        #[arg(value_parser = single_target)]
        name: String,
        /// Existing profile name to inherit settings from.
        #[arg(long)]
        profile: Option<String>,
        /// Target execution kind (required unless inherited from --profile).
        #[arg(long = "type", value_enum)]
        kind: Option<enderpin::model::TargetType>,
        /// Minecraft version override (defaults to workspace minecraft or profile).
        #[arg(long, value_name = "VERSION")]
        minecraft: Option<String>,
        /// Runtime loader (required unless inherited from --profile).
        #[arg(long, value_parser = ["vanilla", "fabric", "paper", "velocity"])]
        loader: Option<String>,
        /// Exact loader version/build (required for Velocity unless inherited).
        #[arg(long, value_name = "VERSION")]
        loader_version: Option<String>,
        /// Maximum Java heap in MiB (256..=1048576).
        #[arg(long, value_parser = clap::value_parser!(u32).range(256..=1_048_576), value_name = "MIB")]
        memory_mib: Option<u32>,
        /// Package group names, separated by commas.
        #[arg(long, value_delimiter = ',')]
        groups: Vec<String>,
        /// Shared file group names, separated by commas.
        #[arg(long, value_delimiter = ',')]
        file_groups: Vec<String>,
        /// Skip runtime downloads and default config generation.
        #[arg(long)]
        no_sync: bool,
        /// Disable interactive prompts; supply required choices as options.
        #[arg(long)]
        no_interactive: bool,
        /// Emit machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Emit the versioned, redacted configuration inspection document.
    Show {
        #[arg(long, default_value = "all")]
        target: String,
        #[arg(long, required = true)]
        resolved: bool,
        #[arg(long, required = true)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum PermissionCommand {
    /// Show a readable summary; --json includes the complete plan and fingerprint.
    Show,
    /// Review and confirm in a terminal, or approve an exact fingerprint in automation.
    Approve { fingerprint: Option<String> },
    /// Forget approval; already running games must be stopped first.
    Revoke,
    /// Allow an existing external folder; read-only unless --write is given. Clears approval.
    AllowFolder {
        path: PathBuf,
        #[arg(long)]
        write: bool,
    },
    /// Remove an external folder and its approval (the folder itself is kept).
    RemoveFolder { path: PathBuf },
}

#[derive(Args)]
struct PackageArgs {
    source: String,
    #[arg(long)]
    name: Option<String>,
    /// Required for direct URLs; inferred for Modrinth projects.
    #[arg(long, value_enum)]
    kind: Option<Kind>,
    /// An exact Modrinth version ID.
    #[arg(long)]
    version_id: Option<String>,
    #[arg(long)]
    prerelease: bool,
    #[arg(long, value_delimiter = ',')]
    optional: Vec<String>,
    #[arg(long)]
    filename: Option<String>,
}

#[derive(Args)]
struct SyncArgs {
    /// Preview managed files and locks without installation. Resolution can use the network.
    #[arg(long)]
    dry_run: bool,
    /// Require matching package and runtime locks; do not resolve configuration changes.
    #[arg(long)]
    locked: bool,
    /// Use existing locks and cached downloads only.
    #[arg(long)]
    offline: bool,
    /// Ignore local package exclusions in .enderpinignore.
    #[arg(long)]
    no_ignore: bool,
}

impl Cli {
    fn target(&self) -> Option<&str> {
        match &self.command {
            Command::Init(args) => Some(&args.target),
            Command::Status { target, .. } | Command::Diff { target, .. } => target.as_deref(),
            Command::Run { target, .. } => target.as_deref(),
            Command::Permissions { selection, .. } | Command::Search { selection, .. } => {
                selection.target.as_deref()
            }
            Command::Add { selection, .. }
            | Command::Remove { selection, .. }
            | Command::Sync { selection, .. }
            | Command::Lock { selection, .. }
            | Command::Update { selection }
            | Command::Restore { selection, .. }
            | Command::List { selection } => selection.target.as_deref(),
            _ => None,
        }
    }
    fn default_target_name(&self, manifest: &Manifest, allow_all: bool) -> Result<String> {
        if let Some(name) = self.target() {
            return Ok(name.to_owned());
        }
        if manifest.targets.contains_key("client") {
            return Ok("client".into());
        }
        if manifest.targets.len() == 1 {
            return manifest
                .targets
                .keys()
                .next()
                .cloned()
                .context("manifest has no targets");
        }
        let available = manifest
            .targets
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        let hint = if allow_all { " or --target all" } else { "" };
        bail!("multiple targets exist ({available}); specify --target <NAME>{hint}")
    }
    fn single_target(&self, manifest: &Manifest) -> Result<String> {
        let name = self.default_target_name(manifest, false)?;
        ensure!(name != "all", "this command requires one named target");
        manifest.target(&name).with_context(|| {
            let available = manifest
                .targets
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            format!("available targets: {available}")
        })?;
        Ok(name)
    }
    fn targets(&self, manifest: &Manifest) -> Result<Vec<String>> {
        let selected = self.default_target_name(manifest, true)?;
        if selected == "all" {
            Ok(manifest.targets.keys().cloned().collect())
        } else {
            manifest.target(&selected).with_context(|| {
                let available = manifest
                    .targets
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("available targets: {available}")
            })?;
            Ok(vec![selected])
        }
    }
    fn json(&self) -> bool {
        match &self.command {
            Command::Status { json, .. } | Command::Diff { json, .. } => *json,
            Command::Target {
                action: TargetCommand::List { json } | TargetCommand::Add { json, .. },
            } => *json,
            Command::Permissions { selection, .. } | Command::Search { selection, .. } => {
                selection.json
            }
            Command::Add { selection, .. }
            | Command::Remove { selection, .. }
            | Command::Sync { selection, .. }
            | Command::Lock { selection, .. }
            | Command::Update { selection }
            | Command::Restore { selection, .. }
            | Command::List { selection } => selection.json,
            _ => false,
        }
    }
    fn prompts(&self) -> Option<&Prompts> {
        match &self.command {
            Command::Init(args) => Some(&args.prompts),
            Command::Add { prompts, .. } | Command::Search { prompts, .. } => Some(prompts),
            _ => None,
        }
    }
    fn workspace_directory(&self) -> &std::path::Path {
        self.directory
            .as_deref()
            .unwrap_or_else(|| std::path::Path::new("."))
    }
    fn interactive(&self) -> bool {
        let disabled = self.prompts().is_some_and(|p| p.no_interactive)
            || matches!(
                &self.command,
                Command::Run {
                    no_interactive: true,
                    ..
                } | Command::Permissions {
                    no_interactive: true,
                    ..
                } | Command::Target {
                    action: TargetCommand::Add {
                        no_interactive: true,
                        ..
                    }
                }
            );
        !disabled
            && !self.json()
            && io::stdin().is_terminal()
            && io::stdout().is_terminal()
            && io::stderr().is_terminal()
    }
    fn yes(&self) -> bool {
        self.prompts().is_some_and(|p| p.yes)
    }
    fn emit(&self, value: &impl Serialize, message: impl AsRef<str>) -> Result<()> {
        if self.json() {
            println!("{}", serde_json::to_string_pretty(value)?);
        } else {
            println!("{}", message.as_ref());
        }
        Ok(())
    }
}

fn jvm_arg(value: &str) -> Result<String> {
    enderpin::model::jvm_argument(value)?;
    Ok(value.to_owned())
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| {
            !c.is_control()
                && !('\u{202a}'..='\u{202e}').contains(c)
                && !('\u{2066}'..='\u{2069}').contains(c)
        })
        .collect()
}

fn read_snapshot(cli: &Cli) -> Result<(PathBuf, Manifest, Lockfile)> {
    let root = cli.workspace_directory().canonicalize().with_context(|| {
        format!(
            "workspace does not exist: {} (run `enderpin init`)",
            cli.workspace_directory().display()
        )
    })?;
    let manifest_text = enderpin::storage::read_optional(&root, "enderpin.toml")?
        .context("enderpin.toml not found; run `enderpin init`")?;
    let manifest = Manifest::parse(&manifest_text)?;
    let current_lock: Lockfile = enderpin::storage::read_optional(&root, "enderpin.lock")?
        .as_deref()
        .map(toml::from_str)
        .transpose()
        .context("invalid enderpin.lock")?
        .unwrap_or_default();
    current_lock.validate()?;
    Ok((root, manifest, current_lock))
}

pub fn entry() {
    let cli = Cli::parse();
    if let Command::Config {
        action: ConfigCommand::Show { target, .. },
    } = &cli.command
    {
        match enderpin::config::inspect(cli.workspace_directory(), target) {
            Ok(document) => println!("{document}"),
            Err(error) => {
                eprintln!(
                    "{}",
                    serde_json::json!({"schema_version": 1, "error": error})
                );
                std::process::exit(1);
            }
        }
        return;
    }
    if let Err(error) = run(&cli) {
        if cli.json() {
            eprintln!("{}", serde_json::json!({"error": format!("{error:#}")}));
        } else {
            eprintln!("error: {}", clean(&format!("{error:#}")));
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests;
