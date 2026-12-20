use std::{collections::BTreeMap, fs, path::Path, process::Command};

use anyhow::Result;
use enderpin::{
    Manifest,
    model::{LockedPackage, Lockfile, TargetLock},
    runtime::{Algorithm, Download, JavaLock, RuntimeLock},
};
use serde_json::{Value, json};

const MANIFEST: &str = r#"
format = 4
minecraft = "1.21.1"
[groups.common.packages]
proxy = { modrinth = "fabricproxy-lite" }
[groups.unused.packages]
unused = { modrinth = "unused" }
[profiles.backend]
type = "server"
loader = "fabric"
groups = ["common", "unused"]
file_groups = ["common"]
memory_mib = 4096
jvm_args = ["-XX:+UseZGC"]
[profiles.backend.packages]
local = { modrinth = "before" }
[targets.survival]
profile = "backend"
groups = ["common"]
memory_mib = 3072
jvm_args = ["-Dinnocent=JVM_SECRET"]
disabled = ["proxy"]
[targets.survival.packages]
local = { url = "https://example.org/URL_SECRET.jar?token=QUERY_SECRET", filename = "local.jar" }
[targets.creative]
profile = "backend"
groups = []
file_groups = []
jvm_args = []
"#;

fn inspect(root: &Path, target: &str, success: bool) -> Result<Value> {
    let result = Command::new(env!("CARGO_BIN_EXE_enderpin"))
        .args(["-C", root.to_str().expect("path"), "--cache-dir"])
        .arg(root.join("unused-cache"))
        .args(["config", "show", "--resolved", "--target", target, "--json"])
        .output()?;
    assert_eq!(
        result.status.success(),
        success,
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let output = if success {
        assert!(result.stderr.is_empty());
        &result.stdout
    } else {
        assert!(result.stdout.is_empty());
        &result.stderr
    };
    for secret in [
        "JVM_SECRET",
        "URL_SECRET",
        "QUERY_SECRET",
        "NATIVE_SECRET",
        "PARSE_SECRET",
    ] {
        assert!(!String::from_utf8_lossy(output).contains(secret));
    }
    let document: Value = serde_json::from_slice(output)?;
    assert_eq!(document["schema_version"], 1);
    Ok(document)
}

fn snapshot(root: &Path) -> Result<BTreeMap<String, (Vec<u8>, std::time::SystemTime)>> {
    let mut result = BTreeMap::new();
    for item in fs::read_dir(root)? {
        let path = item?.path();
        let name = path
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        result.insert(
            name.clone(),
            (
                if path.is_file() {
                    fs::read(&path)?
                } else {
                    vec![]
                },
                path.metadata()?.modified()?,
            ),
        );
        if path.is_dir() {
            result.extend(
                snapshot(&path)?
                    .into_iter()
                    .map(|(key, value)| (format!("{name}/{key}"), value)),
            );
        }
    }
    Ok(result)
}

#[test]
fn resolves_named_targets_sources_replacements_and_files_without_writes() -> Result<()> {
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("enderpin.toml"), MANIFEST)?;
    for directory in [
        "shared/common/files",
        "survival/files",
        ".enderpin/transaction",
    ] {
        fs::create_dir_all(root.path().join(directory))?;
    }
    fs::write(root.path().join("shared/common/files/config.txt"), "shared")?;
    fs::write(
        root.path().join("survival/files/config.txt"),
        "NATIVE_SECRET",
    )?;
    fs::write(
        root.path().join(".enderpin/transaction/marker"),
        "untouched",
    )?;
    let before = snapshot(root.path())?;
    let document = inspect(root.path(), "all", true)?;
    let survival = &document["targets"]["survival"];
    assert_eq!(survival["launch"]["memory_mib"], 3072);
    assert_eq!(
        survival["launch"]["jvm_args"],
        json!(["-Dinnocent=[REDACTED]"])
    );
    assert_eq!(survival["sources"]["memory_mib"], "targets.survival");
    assert_eq!(survival["sources"]["loader"], "profiles.backend");
    assert_eq!(survival["sources"]["minecraft"], "manifest");
    assert_eq!(survival["sources"]["permissions"], "default");
    assert_eq!(
        survival["packages"]["proxy"]["sources"],
        json!(["groups.common"])
    );
    assert_eq!(
        survival["packages"]["local"]["sources"],
        json!(["targets.survival"])
    );
    assert!(
        survival["packages"]["local"]["declaration"]
            .get("modrinth")
            .is_none()
    );
    assert!(survival["packages"].get("unused").is_none());
    assert_eq!(survival["disabled"], json!(["proxy"]));
    assert_eq!(
        survival["files"]["survival/run/config.txt"],
        "survival/files/config.txt"
    );
    assert_eq!(
        survival["file_inputs"],
        json!(["shared/common/files", "survival/files"])
    );
    assert_eq!(survival["lock"]["packages"]["status"], "missing");
    let creative = &document["targets"]["creative"];
    assert_eq!(creative["launch"]["memory_mib"], 4096);
    assert_eq!(creative["launch"]["jvm_args"], json!([]));
    assert_eq!(creative["groups"], json!([]));
    assert_eq!(creative["files"], json!({}));
    assert_eq!(
        creative["packages"]["local"]["sources"],
        json!(["profiles.backend"])
    );
    assert!(document["targets"].get("server").is_none());
    assert_eq!(
        inspect(root.path(), "server", false)?["error"]["code"],
        "unknown_target"
    );
    assert_eq!(before, snapshot(root.path())?);
    Ok(())
}

#[test]
fn reports_current_stale_and_missing_locks_without_downloads() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (manifest_text, lock) = paper_fixture()?;
    fs::write(root.path().join("enderpin.toml"), manifest_text)?;
    fs::write(root.path().join("enderpin.lock"), toml::to_string(&lock)?)?;
    let before = snapshot(root.path())?;
    let document = inspect(root.path(), "world", true)?;
    assert_eq!(
        document["targets"]["world"]["lock"]["runtime"]["identity"]["loader_version"],
        "42"
    );
    assert_eq!(document["targets"]["world"]["diagnostics"], json!([]));
    assert_eq!(
        document["targets"]["world"]["lock"]["packages"]["identities"][0]["key"],
        "url:plugin"
    );
    assert_eq!(
        document["targets"]["world"]["lock"]["packages"]["identities"][0]["roots"],
        json!(["plugin"])
    );
    assert_eq!(before, snapshot(root.path())?);
    fs::write(
        root.path().join("enderpin.toml"),
        manifest_text.replace("1.21.1", "1.21.2"),
    )?;
    let document = inspect(root.path(), "world", true)?;
    assert_eq!(
        document["targets"]["world"]["lock"]["runtime"]["status"],
        "stale"
    );
    assert_eq!(
        document["targets"]["world"]["lock"]["packages"]["status"],
        "stale"
    );
    fs::write(root.path().join("enderpin.lock"), "PARSE_SECRET = invalid")?;
    assert_eq!(
        inspect(root.path(), "world", false)?["error"]["code"],
        "invalid_lock"
    );
    Ok(())
}

#[test]
fn rejects_conflicts_and_redacts_errors_and_reports_compatibility() -> Result<()> {
    let root = tempfile::tempdir()?;
    assert_eq!(
        inspect(root.path(), "all", false)?["error"]["code"],
        "manifest_missing"
    );
    for manifest in [
        MANIFEST
            .replace(
                "[groups.unused.packages]\nunused",
                "[groups.unused.packages]\nproxy",
            )
            .replace("groups = [\"common\"]", "groups = [\"common\", \"unused\"]"),
        MANIFEST.replace("type = \"server\"", "type = \"PARSE_SECRET\""),
        "PARSE_SECRET = invalid".into(),
    ] {
        fs::write(root.path().join("enderpin.toml"), manifest)?;
        assert_eq!(
            inspect(root.path(), "all", false)?["error"]["code"],
            "invalid_manifest"
        );
    }
    fs::write(root.path().join("enderpin.toml"), MANIFEST)?;
    fs::create_dir_all(root.path().join("shared/common/files"))?;
    fs::create_dir_all(root.path().join("shared/other/files"))?;
    fs::write(root.path().join("shared/common/files/config"), "one")?;
    fs::write(root.path().join("shared/other/files/config"), "two")?;
    fs::write(
        root.path().join("enderpin.toml"),
        MANIFEST.replace(
            "file_groups = [\"common\"]",
            "file_groups = [\"common\", \"other\"]",
        ),
    )?;
    assert_eq!(
        inspect(root.path(), "all", false)?["error"]["code"],
        "invalid_file_inputs"
    );
    fs::write(
        root.path().join("enderpin.toml"),
        "format=4\nminecraft='1.21.1'\n[targets.world]\ntype='server'\nloader='paper'\n[targets.world.packages.bad]\nmodrinth='bad'\n",
    )?;
    let document = inspect(root.path(), "world", true)?;
    assert!(
        document["targets"]["world"]["diagnostics"]
            .as_array()
            .expect("diagnostics")
            .iter()
            .any(|d| d["code"] == "incompatible_package_kind" && d["severity"] == "error")
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn read_only_directory_works_and_symlinked_inputs_fail_safely() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir()?;
    fs::write(root.path().join("enderpin.toml"), MANIFEST)?;
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o555))?;
    let result = inspect(root.path(), "all", true);
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755))?;
    result?;
    fs::create_dir_all(root.path().join("survival/files"))?;
    symlink(
        root.path().join("enderpin.toml"),
        root.path().join("survival/files/unsafe"),
    )?;
    assert_eq!(
        inspect(root.path(), "all", false)?["error"]["code"],
        "invalid_file_inputs"
    );
    fs::remove_file(root.path().join("survival/files/unsafe"))?;
    symlink(
        root.path().join("enderpin.toml"),
        root.path().join("enderpin.lock"),
    )?;
    assert_eq!(
        inspect(root.path(), "all", false)?["error"]["code"],
        "lock_unreadable"
    );
    Ok(())
}

fn paper_fixture() -> Result<(&'static str, Lockfile)> {
    let manifest_text = "format=4\nminecraft='1.21.1'\n[targets.world]\ntype='server'\nloader='paper'\n[targets.world.packages.plugin]\nkind='plugin'\nurl='https://example.org/QUERY_SECRET.jar'\nfilename='plugin.jar'\n";
    let manifest = Manifest::parse(manifest_text)?;
    let download = Download {
        url: "https://example.org/QUERY_SECRET".into(),
        algorithm: Algorithm::Sha256,
        hash: "a".repeat(64),
        filename: "runtime.jar".into(),
        size: Some(1),
    };
    let mut lock = Lockfile::default();
    lock.targets.insert(
        "world".into(),
        TargetLock {
            fingerprint: manifest.fingerprint("world")?,
            minecraft: "1.21.1".into(),
            loader: "paper".into(),
            requests: manifest.requests("world")?,
            packages: vec![LockedPackage {
                key: "url:plugin".into(),
                name: "plugin".into(),
                kind: enderpin::Kind::Plugin,
                project: None,
                version: None,
                version_number: Some("JVM_SECRET".into()),
                url: "https://example.org/QUERY_SECRET.jar".into(),
                filename: "plugin.jar".into(),
                sha512: "b".repeat(128),
                size: 1,
                default_sides: vec![enderpin::Side::Server],
                roots: vec!["plugin".into()],
                required: vec![],
                incompatible: vec![],
                optional: vec![],
            }],
        },
    );
    lock.runtimes.insert(
        "world".into(),
        RuntimeLock {
            fingerprint: RuntimeLock::fingerprint(&manifest, "world")?,
            minecraft: "1.21.1".into(),
            loader: "paper".into(),
            loader_version: "42".into(),
            metadata: download.clone(),
            java: JavaLock {
                release: "21".into(),
                major: 21,
                platforms: BTreeMap::from([("linux-x86_64".into(), download.clone())]),
            },
            fabric_libraries: vec![],
            fabric_jvm: vec![],
            server_jar: Some(download),
        },
    );
    Ok((manifest_text, lock))
}

fn invoke(root: &Path, args: &[&str]) -> Result<std::process::Output> {
    Ok(Command::new(env!("CARGO_BIN_EXE_enderpin"))
        .arg("-C")
        .arg(root)
        .arg("--cache-dir")
        .arg(root.join("cache"))
        .args(args)
        .output()?)
}
fn report(root: &Path, args: &[&str]) -> Result<Value> {
    let output = invoke(root, args)?;
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

#[test]
fn readonly_commands_validate_both_locks_and_compare_artifacts() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (text, mut lock) = paper_fixture()?;
    fs::write(root.join("enderpin.toml"), text)?;
    let previous = root.join("old.lock");
    let args = [
        "diff",
        "--from",
        previous.to_str().expect("valid test fixture"),
        "--json",
    ];
    fs::write(&previous, "format=999")?;
    assert!(!invoke(root, &args)?.status.success());
    fs::write(&previous, toml::to_string(&lock)?)?;
    fs::write(root.join("enderpin.lock"), "format=999")?;
    for command in [&args[..], &["status"], &["diff"]] {
        assert!(!invoke(root, command)?.status.success());
    }
    lock.targets
        .get_mut("world")
        .expect("valid test fixture")
        .packages[0]
        .sha512 = "c".repeat(128);
    lock.runtimes
        .get_mut("world")
        .expect("valid test fixture")
        .metadata
        .hash = "b".repeat(64);
    fs::write(root.join("enderpin.lock"), toml::to_string(&lock)?)?;
    let diff = report(root, &args)?;
    assert_eq!(
        diff["targets"][0]["package_changes"][0]["action"],
        "updated"
    );
    assert_eq!(
        diff["targets"][0]["runtime_changes"][0]["action"],
        "updated"
    );
    assert!(!diff.to_string().contains("QUERY_SECRET"));
    Ok(())
}

#[test]
fn status_checks_real_approval_and_diff_reports_pending_removal() -> Result<()> {
    use enderpin::sandbox::permissions::{Local, inspect};
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let (text, mut lock) = paper_fixture()?;
    let manifest = Manifest::parse(text)?;
    fs::write(root.join("enderpin.toml"), text)?;
    let pkg = &mut lock
        .targets
        .get_mut("world")
        .expect("valid test fixture")
        .packages[0];
    pkg.sha512 = enderpin::model::hash_bytes(b"x");
    let path = root.join(pkg.relative_path("world"));
    fs::create_dir_all(path.parent().expect("valid test fixture"))?;
    fs::write(path, b"x")?;
    fs::write(root.join("enderpin.lock"), toml::to_string(&lock)?)?;
    let local = root.join(".enderpin/world");
    fs::create_dir_all(&local)?;
    let file = local.join("permissions.toml");
    let status = || -> Result<Value> {
        Ok(report(&root, &["status", "--json"])?["targets"][0]["approval"].clone())
    };
    assert_eq!(status()?, "pending");
    fs::write(&file, "bad = [")?;
    assert_eq!(status()?, "invalid");
    let fp = inspect(&root, &manifest, &lock, "world", Local::default())?.fingerprint()?;
    fs::write(&file, format!("approved='{fp}'"))?;
    let before = snapshot(&root)?;
    assert_eq!(status()?, "approved");
    assert_eq!(before, snapshot(&root)?);
    let hash = enderpin::model::hash_bytes(b"a");
    fs::write(
        local.join("state.toml"),
        format!("format=4\nfiles={{}}\n[shared.'world/run/config.txt']\nsha512='{hash}'\nsize=1"),
    )?;
    for (content, conflict) in [("a", false), ("b", true)] {
        fs::write(root.join("world/run/config.txt"), content)?;
        assert_eq!(status()?, "stale");
        let diff = report(&root, &["diff", "--json"])?;
        assert_eq!(
            diff["targets"][0]["removals"]["world/run/config.txt"],
            conflict
        );
    }
    Ok(())
}

#[test]
fn group_add_does_not_require_default_target() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    fs::write(root.join("enderpin.toml"), MANIFEST)?;
    let out = invoke(
        root,
        &[
            "add",
            "https://example.org/test.jar",
            "--kind",
            "mod",
            "--name",
            "demo",
            "--group",
            "unused",
        ],
    )?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        Manifest::parse(&fs::read_to_string(root.join("enderpin.toml"))?)?.groups["unused"]
            .packages
            .contains_key("demo")
    );
    Ok(())
}

#[test]
fn target_add_preparation_failure_preserves_manifest_and_allows_retry() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let text = include_str!("fixtures/empty-workspace.toml");
    fs::write(root.join("enderpin.toml"), text)?;
    // A leftover runtime pin for a removed target, with a corrupt cache entry.
    let (_, mut lock) = paper_fixture()?;
    lock.targets.clear();
    let original = toml::to_string(&lock)?;
    fs::write(root.join("enderpin.lock"), &original)?;
    let cache = root.join(format!("cache/runtime/sha256-{}", "a".repeat(64)));
    fs::create_dir_all(&cache)?;
    fs::write(cache.join("runtime.jar"), "x")?;
    let mut args = vec![
        "target",
        "add",
        "world",
        "--type",
        "server",
        "--loader",
        "paper",
        "--no-interactive",
    ];
    let out = invoke(root, &args)?;
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && err.contains("runtime hash mismatch"),
        "{err}"
    );
    assert_eq!(fs::read_to_string(root.join("enderpin.toml"))?, text);
    assert_eq!(fs::read_to_string(root.join("enderpin.lock"))?, original);
    args.push("--no-sync");
    let out = invoke(root, &args)?;
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(())
}

#[test]
fn dry_run_previews_files_without_installing_or_creating_cache() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (text, lock) = paper_fixture()?;
    fs::write(root.join("enderpin.toml"), text)?;
    fs::write(root.join("enderpin.lock"), toml::to_string_pretty(&lock)?)?;
    fs::create_dir_all(root.join("world/files"))?;
    fs::write(root.join("world/files/server.properties"), "motd=hi")?;
    let before = snapshot(root)?;
    let args = ["sync", "--dry-run", "--locked", "--offline", "--json"];
    let plan = report(root, &args)?;
    assert_eq!(plan["dry_run"], true);
    assert_eq!(
        plan["added"],
        json!([
            "world/run/server.properties",
            "world/run/plugins/plugin.jar"
        ])
    );
    assert_eq!(plan["lock_updated"], false);
    assert_eq!(plan["state_changes"], json!([".enderpin/world/state.toml"]));
    assert_eq!(before, snapshot(root)?);
    fs::create_dir_all(root.join("world/run"))?;
    fs::create_dir_all(root.join(".enderpin/world"))?;
    let hash = enderpin::model::hash_bytes(b"x");
    fs::write(
        root.join(".enderpin/world/state.toml"),
        format!(
            "format=4\nfiles={{}}\n[shared.'world/run/server.properties']\nsha512='{hash}'\nsize=1\n[shared.'world/run/old.txt']\nsha512='{hash}'\nsize=1"
        ),
    )?;
    for file in ["server.properties", "old.txt"] {
        fs::write(root.join("world/run").join(file), "x")?;
    }
    let before = snapshot(root)?;
    let plan = report(root, &args)?;
    assert_eq!(plan["modified"], json!(["world/run/server.properties"]));
    assert_eq!(plan["removed"], json!(["world/run/old.txt"]));
    assert_eq!(before, snapshot(root)?);
    fs::write(root.join("world/run/old.txt"), "local edit")?;
    let before = snapshot(root)?;
    let conflict = invoke(root, &args)?;
    assert!(!conflict.status.success());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("shared file conflict"));
    assert_eq!(before, snapshot(root)?);
    Ok(())
}

#[test]
fn dry_run_checks_pins_and_refuses_pending_transactions() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let (text, mut lock) = paper_fixture()?;
    fs::write(root.join("enderpin.toml"), text)?;
    lock.targets.get_mut("world").expect("fixture").fingerprint = "a".repeat(128);
    fs::write(root.join("enderpin.lock"), toml::to_string_pretty(&lock)?)?;
    let before = snapshot(root)?;
    let output = invoke(root, &["sync", "--dry-run", "--locked"])?;
    assert!(!output.status.success());
    let plan = report(root, &["sync", "--dry-run", "--json"])?;
    assert_eq!(plan["package_lock_changes"], json!(["world"]));
    assert_eq!(plan["lock_updated"], true);
    assert_eq!(before, snapshot(root)?);
    fs::create_dir_all(root.join(".enderpin/transaction"))?;
    let before = snapshot(root)?;
    let output = invoke(root, &["sync", "--dry-run"])?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("pending transaction"));
    assert_eq!(before, snapshot(root)?);
    Ok(())
}

#[test]
fn dry_run_matches_offline_workspace_apply_and_then_is_clean() -> Result<()> {
    use enderpin::{SyncOptions, Workspace};
    let temp = tempfile::tempdir()?;
    let root = temp.path();
    let cache = tempfile::tempdir()?;
    let (text, mut lock) = paper_fixture()?;
    let hash = enderpin::model::hash_bytes(b"x");
    fs::write(cache.path().join(&hash), b"x")?;
    lock.targets.get_mut("world").expect("fixture").packages[0].sha512 = hash;
    fs::write(root.join("enderpin.toml"), text)?;
    fs::write(root.join("enderpin.lock"), toml::to_string_pretty(&lock)?)?;
    fs::create_dir_all(root.join("world/files"))?;
    let file = root.join("world/files/server.properties");
    fs::write(&file, "motd=one")?;
    let args = [
        "sync",
        "--dry-run",
        "--offline",
        "--target",
        "all",
        "--json",
    ];
    for step in 0..3 {
        if step == 1 {
            fs::write(&file, "motd=two")?;
        }
        if step == 2 {
            fs::remove_file(&file)?;
        }
        let preview = report(root, &args)?;
        let mut ws = Workspace::open(root, cache.path())?;
        let applied = ws.sync(
            ws.manifest.clone(),
            &["world"],
            SyncOptions {
                offline: true,
                ..Default::default()
            },
            |_| {},
        )?;
        let mut writes = preview["added"].as_array().expect("added").clone();
        writes.extend(
            preview["modified"]
                .as_array()
                .expect("modified")
                .iter()
                .cloned(),
        );
        assert_eq!(json!(writes), json!(applied.added));
        assert_eq!(preview["removed"], json!(applied.removed));
        assert_eq!(preview["lock_updated"], applied.lock_updated);
        drop(ws);
        let clean = report(root, &args)?;
        for field in ["added", "modified", "removed", "state_changes"] {
            assert_eq!(clean[field], json!([]));
        }
    }
    Ok(())
}
