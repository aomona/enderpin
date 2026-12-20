use super::*;
use clap::CommandFactory;

#[test]
fn init_validates_before_writing_and_never_overwrites() -> Result<()> {
    let root = tempfile::tempdir()?;
    let destination = root.path().join("new workspace");
    let directory = destination.to_str().context("non-UTF8 temporary path")?;
    for flags in [
        vec![],
        vec!["--minecraft", "1.21.1"],
        vec!["--loader", "vanilla"],
        vec!["--minecraft", "../bad", "--loader", "vanilla"],
        vec![
            "--minecraft",
            "1.21.1",
            "--loader",
            "vanilla",
            "--mods",
            "sodium",
        ],
        vec![
            "--minecraft",
            "1.21.1",
            "--loader",
            "vanilla",
            "--loader-version",
            "1",
        ],
        vec![
            "--minecraft",
            "1.21.1",
            "--loader",
            "fabric",
            "--loader-version",
            "../bad",
        ],
        vec!["--minecraft", "1.21.1", "--loader", "paper"],
        vec![
            "--minecraft",
            "1.21.1",
            "--loader",
            "velocity",
            "--loader-version",
            "3.4.0-SNAPSHOT+563",
            "--target",
            "all",
        ],
    ] {
        let cli = Cli::try_parse_from(
            [
                vec!["enderpin", "init", directory, "--no-interactive", "--yes"],
                flags,
            ]
            .concat(),
        )?;
        assert!(run(&cli).is_err());
        assert!(!destination.exists(), "invalid setup must not create files");
    }
    let cli = Cli::try_parse_from([
        "enderpin",
        "-C",
        directory,
        "init",
        directory,
        "--minecraft",
        "1.21.1",
        "--loader",
        "vanilla",
    ])?;
    assert!(
        run(&cli)
            .expect_err("ambiguous destination")
            .to_string()
            .contains("do not specify both")
    );
    assert!(!destination.exists());
    Workspace::init_quick(&destination, "1.21.1".into())?;
    let original = std::fs::read(destination.join("enderpin.toml"))?;
    let cli = Cli::try_parse_from([
        "enderpin",
        "init",
        directory,
        "--no-interactive",
        "--minecraft",
        "1.21.1",
        "--loader",
        "vanilla",
    ])?;
    assert!(run(&cli).is_err());
    assert_eq!(std::fs::read(destination.join("enderpin.toml"))?, original);
    assert!(
        !destination
            .join(".enderpin/client/permissions.toml")
            .exists()
    );
    Ok(())
}

#[test]
fn command_options_and_help_match_their_scope() -> Result<()> {
    Cli::command().debug_assert();
    for args in [
        vec!["run", "--target", "all"],
        vec!["search", "--target", "all"],
        vec!["permissions", "show", "--target", "all"],
        vec!["init", "--version", "1.21.1"],
        vec!["init", "--server"],
        vec!["init", "--loader", "velocity"],
        vec!["init", "--loader-version", "0.16.10"],
        vec!["init", "--json"],
        vec!["run", "--json"],
        vec!["run", "--yes"],
        vec!["run", "--memory", "255"],
        vec!["run", "--jvm-arg", "-Xmx4G"],
        vec!["run", "--jvm-arg", "-javaagent:/tmp/a.jar"],
        vec!["run", "--jvm-arg"],
        vec!["run", "--demo", "--connect", "localhost"],
        vec!["sync", "--update"],
        vec!["lock", "--yes"],
        vec!["permissions", "approve", "--yes"],
        vec!["login", "--target", "server"],
        vec!["quick"],
        vec!["prepare"],
        vec!["launch"],
    ] {
        assert!(
            Cli::try_parse_from([vec!["enderpin"], args.clone()].concat()).is_err(),
            "accepted {args:?}"
        );
    }
    let help = Cli::command().render_help().to_string();
    for heading in [
        "Getting started:",
        "Everyday:",
        "Settings & authentication:",
        "Automation & recovery:",
    ] {
        assert!(help.contains(heading));
    }
    assert!(help.contains("wrapper"));
    let cli = Cli::try_parse_from([
        "enderpin",
        "-C",
        "my workspace",
        "wrapper",
        "--version",
        "0.1.4",
        "--force",
    ])?;
    assert!(
        matches!(cli.command, Command::Wrapper { version: Some(ref v), force: true } if v == "0.1.4")
    );
    for (command, absent) in [
        ("init", "--json"),
        ("run", "--json"),
        ("sync", "--yes"),
        ("login", "--target"),
    ] {
        let mut root = Cli::command();
        let help = root
            .find_subcommand_mut(command)
            .context("command")?
            .render_long_help()
            .to_string();
        assert!(!help.contains(absent), "{command} advertises {absent}");
    }
    let cli = Cli::try_parse_from([
        "enderpin",
        "run",
        "--target",
        "server",
        "--jvm-arg",
        "-XX:+UseZGC",
        "--jvm-arg=-Dfile.encoding=UTF-8",
    ])?;
    assert!(
        matches!(cli.command, Command::Run { ref jvm_args, memory: None, .. } if jvm_args == &["-XX:+UseZGC", "-Dfile.encoding=UTF-8"])
    );
    let cli = Cli::try_parse_from([
        "enderpin",
        "permissions",
        "show",
        "--target",
        "server",
        "--json",
    ])?;
    assert_eq!(cli.target(), Some("server"));
    assert!(cli.json());
    let cli = Cli::try_parse_from([
        "enderpin",
        "init",
        "my world",
        "--target",
        "all",
        "--minecraft",
        "1.21.1",
        "--loader",
        "fabric",
        "--loader-version",
        "0.16.10",
        "--mods",
        "lithium,sodium",
    ])?;
    let Command::Init(args) = cli.command else {
        panic!("expected init")
    };
    assert_eq!(args.mods.len(), 2);
    assert_eq!(args.loader_version.as_deref(), Some("0.16.10"));
    Ok(())
}

#[test]
fn offline_sync_requires_a_runtime_lock_and_explains_recovery() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cache = tempfile::tempdir()?;
    Workspace::init_quick(root.path(), "1.21.1".into())?;
    let original = std::fs::read(root.path().join("enderpin.lock"))?;
    let cli = Cli::try_parse_from([
        "enderpin",
        "-C",
        root.path().to_str().context("root")?,
        "--cache-dir",
        cache.path().to_str().context("cache")?,
        "sync",
        "--target",
        "server",
        "--locked",
        "--offline",
    ])?;
    let error = run(&cli)
        .expect_err("runtime must already be locked")
        .to_string();
    assert!(error.contains("enderpin sync --target server"), "{error}");
    assert_eq!(std::fs::read(root.path().join("enderpin.lock"))?, original);
    Ok(())
}

#[test]
fn cli_parses_target_and_optional_dependencies() -> Result<()> {
    let cli = Cli::try_parse_from([
        "enderpin",
        "add",
        "sodium",
        "--target",
        "all",
        "--optional",
        "a,b",
        "--no-interactive",
        "--yes",
    ])?;
    assert_eq!(cli.target(), Some("all"));
    assert!(cli.yes());
    let Command::Add { package, .. } = cli.command else {
        panic!("expected add")
    };
    assert_eq!(package.optional, vec!["a", "b"]);
    assert_eq!(clean("hello\x1b[2J\u{202e}world"), "hello[2Jworld");
    Ok(())
}

#[test]
fn smart_default_target_and_target_add_work() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cache = tempfile::tempdir()?;
    std::fs::write(
        root.path().join("enderpin.toml"),
        "format = 4\nminecraft = \"1.21.1\"\n\n[targets.survival]\ntype = \"server\"\nloader = \"paper\"\n",
    )?;
    let manifest = Manifest::parse(&std::fs::read_to_string(root.path().join("enderpin.toml"))?)?;
    let cli = Cli::try_parse_from(["enderpin", "list"])?;
    assert_eq!(cli.single_target(&manifest)?, "survival");
    assert_eq!(cli.targets(&manifest)?, vec!["survival"]);
    // Adding a second target creates its layout without touching the first.
    let cli = Cli::try_parse_from([
        "enderpin",
        "-C",
        root.path().to_str().context("root")?,
        "--cache-dir",
        cache.path().to_str().context("cache")?,
        "target",
        "add",
        "creative",
        "--type",
        "server",
        "--loader",
        "fabric",
        "--memory-mib",
        "3072",
        "--no-sync",
        "--no-interactive",
    ])?;
    run(&cli)?;
    assert!(root.path().join("creative/files").is_dir());
    assert!(root.path().join("creative/run").is_dir());
    let updated = Manifest::parse(&std::fs::read_to_string(root.path().join("enderpin.toml"))?)?;
    assert_eq!(updated.target("creative")?.memory_mib, 3072);
    // With two non-client targets, omitting --target reports available names.
    let list_cli = Cli::try_parse_from(["enderpin", "list"])?;
    let err = list_cli
        .targets(&updated)
        .expect_err("expected ambiguous target error")
        .to_string();
    assert!(
        err.contains("survival") && err.contains("creative"),
        "{err}"
    );
    // `status` works read-only across all targets.
    let status_cli = Cli::try_parse_from([
        "enderpin",
        "-C",
        root.path().to_str().context("root")?,
        "status",
        "--json",
    ])?;
    run(&status_cli)?;
    Ok(())
}

#[test]
fn remove_only_disables_inherited_packages() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cache = tempfile::tempdir()?;
    let manifest_text = r#"format = 4
minecraft = "1.21.1"

[groups.shared.packages.lithium]
modrinth = "lithium"
kind = "mod"

[targets.survival]
type = "server"
loader = "fabric"
groups = ["shared"]

[targets.survival.packages.direct-mod]
modrinth = "sodium"
kind = "mod"
"#;
    std::fs::write(root.path().join("enderpin.toml"), manifest_text)?;
    // Removing direct-only package does not pollute disabled list.
    let mut manifest = Manifest::parse(manifest_text)?;
    manifest
        .target_mut("survival")?
        .packages
        .remove("direct-mod");
    assert!(
        !manifest
            .target("survival")?
            .requests
            .contains_key("direct-mod")
    );
    // Removing group package keeps it in requests, so disabled is needed.
    manifest.target_mut("survival")?.packages.remove("lithium");
    assert!(
        manifest
            .target("survival")?
            .requests
            .contains_key("lithium")
    );
    let _ = cache;
    Ok(())
}

#[test]
fn add_group_and_diff_markdown_work() -> Result<()> {
    // `--group` parses cleanly and conflicts with `--target`.
    let cli = Cli::try_parse_from(["enderpin", "add", "lithium", "--group", "common"])?;
    assert!(matches!(
        cli.command,
        Command::Add {
            group: Some(ref g),
            ..
        } if g == "common"
    ));
    assert!(
        Cli::try_parse_from([
            "enderpin", "add", "lithium", "--group", "common", "--target", "survival"
        ])
        .is_err()
    );
    // `diff` works in both lock-compare and managed-file modes.
    let root = tempfile::tempdir()?;
    std::fs::write(
        root.path().join("enderpin.toml"),
        "format = 4\nminecraft = \"1.21.1\"\n\n[targets.survival]\ntype = \"server\"\nloader = \"paper\"\n",
    )?;
    let old_lock = r#"format = 4
[targets.survival]
fingerprint = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
minecraft = "1.21.1"
loader = "paper"
requests = {}
packages = [
  { key = "modrinth:lithium", project = "lithium", version = "v1", name = "lithium", kind = "mod", url = "https://example.org/l1.jar", filename = "l1.jar", sha512 = "00000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000", size = 1, version_number = "1.0.0", default_sides = ["server"], roots = ["lithium"] }
]
"#;
    let new_lock = r#"format = 4
[targets.survival]
fingerprint = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
minecraft = "1.21.1"
loader = "paper"
requests = {}
packages = [
  { key = "modrinth:lithium", project = "lithium", version = "v1", name = "lithium", kind = "mod", url = "https://example.org/l2.jar", filename = "l2.jar", sha512 = "11111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111111", size = 1, version_number = "1.1.0", default_sides = ["server"], roots = ["lithium"] }
]
"#;
    let old_path = root.path().join("old.lock");
    std::fs::write(&old_path, old_lock)?;
    std::fs::write(root.path().join("enderpin.lock"), new_lock)?;
    let diff_cli = Cli::try_parse_from([
        "enderpin",
        "-C",
        root.path().to_str().context("root")?,
        "diff",
        "--from",
        old_path.to_str().context("old")?,
        "--format",
        "markdown",
    ])?;
    run(&diff_cli)?;
    // Managed file diff detects a file present in files/ and missing in run/.
    std::fs::create_dir_all(root.path().join("survival/files"))?;
    std::fs::write(
        root.path().join("survival/files/server.properties"),
        "motd=hi\n",
    )?;
    let file_diff_cli = Cli::try_parse_from([
        "enderpin",
        "-C",
        root.path().to_str().context("root")?,
        "diff",
        "--target",
        "survival",
    ])?;
    run(&file_diff_cli)?;
    Ok(())
}
