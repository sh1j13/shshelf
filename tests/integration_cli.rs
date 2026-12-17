//! End-to-end binary integration tests against the compiled `shshelf` executable.
//!
//! Every test runs in its own isolated temporary workspace (`SHSHELF_WORKSPACE`)
//! and cleans up on drop, never touching the host user's workspace or rc files.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

struct Harness {
    base: PathBuf,
    workspace: PathBuf,
    workdir_a: PathBuf,
    workdir_b: PathBuf,
    legacy_store: PathBuf,
}

impl Harness {
    fn new(name: &str) -> Self {
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let base =
            std::env::temp_dir().join(format!("shshelf-it-{name}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let workspace = base.join("ws");
        let workdir_a = base.join("dir-a");
        let workdir_b = base.join("dir-b");
        let legacy_store = base.join("nonexistent-legacy.json");
        std::fs::create_dir_all(&workdir_a).unwrap();
        std::fs::create_dir_all(&workdir_b).unwrap();
        Self {
            base,
            workspace,
            workdir_a,
            workdir_b,
            legacy_store,
        }
    }

    fn run_in(&self, dir: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_shshelf"))
            .args(args)
            .current_dir(dir)
            .env("SHSHELF_WORKSPACE", &self.workspace)
            .env("SHSHELF_LEGACY_STORE", &self.legacy_store)
            .output()
            .expect("failed to execute shshelf binary")
    }

    fn run_in_with_stdin(&self, dir: &Path, args: &[&str], input: &str) -> Output {
        use std::io::Write;
        use std::process::Stdio;
        let mut child = Command::new(env!("CARGO_BIN_EXE_shshelf"))
            .args(args)
            .current_dir(dir)
            .env("SHSHELF_WORKSPACE", &self.workspace)
            .env("SHSHELF_LEGACY_STORE", &self.legacy_store)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("failed to spawn shshelf binary");
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(input.as_bytes()).unwrap();
        }
        child
            .wait_with_output()
            .expect("failed to wait on shshelf binary")
    }

    fn ok_with_stdin(&self, dir: &Path, args: &[&str], input: &str) -> String {
        let out = self.run_in_with_stdin(dir, args, input);
        assert!(
            out.status.success(),
            "shshelf {:?} failed (code {:?}):\nstdout: {}\nstderr: {}",
            args,
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn ok(&self, dir: &Path, args: &[&str]) -> String {
        let out = self.run_in(dir, args);
        assert!(
            out.status.success(),
            "shshelf {:?} failed (code {:?}):\nstdout: {}\nstderr: {}",
            args,
            out.status.code(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.base);
    }
}

#[test]
fn five_asset_types_cross_directory_backup_restore_and_permissions() {
    let h = Harness::new("full-flow");

    // Create sample script & compose project outside workspace.
    let script = h.workdir_a.join("greet.sh");
    std::fs::write(
        &script,
        "#!/usr/bin/env bash\n# 问候脚本\necho HELLO_SHSHELF\n",
    )
    .unwrap();

    let stack = h.workdir_a.join("demo-stack");
    std::fs::create_dir_all(&stack).unwrap();
    std::fs::write(
        stack.join("compose.yaml"),
        "services:\n  api:\n    image: alpine\n  redis:\n    image: redis:7\n",
    )
    .unwrap();

    // Perform mutations from workdir_a.
    h.ok(
        &h.workdir_a,
        &[
            "script",
            "import",
            &script.display().to_string(),
            "--category",
            "ops",
            "--tags",
            "demo,shell",
        ],
    );
    // Secret env var must reject positional plaintext argv and never echo it.
    let rejected = h.run_in(
        &h.workdir_a,
        &[
            "env",
            "add",
            "SHSHELF_TEST_SECRET",
            "s3cr3t-argv-leak",
            "--profile",
            "default",
            "--secret",
        ],
    );
    assert!(!rejected.status.success());
    assert!(
        !String::from_utf8_lossy(&rejected.stderr).contains("s3cr3t-argv-leak"),
        "secret value must not appear in stderr"
    );
    assert!(
        !String::from_utf8_lossy(&rejected.stdout).contains("s3cr3t-argv-leak"),
        "secret value must not appear in stdout"
    );

    // Pipe secret safely via --stdin.
    h.ok_with_stdin(
        &h.workdir_a,
        &[
            "env",
            "add",
            "SHSHELF_TEST_SECRET",
            "--profile",
            "default",
            "--secret",
            "--stdin",
        ],
        "s3cr3t-value\n",
    );
    // Updating an existing secret env var via positional argv must also fail.
    let set_rejected = h.run_in(
        &h.workdir_a,
        &[
            "env",
            "set",
            "SHSHELF_TEST_SECRET",
            "new-argv-secret",
            "--profile",
            "default",
        ],
    );
    assert!(!set_rejected.status.success());
    assert!(!String::from_utf8_lossy(&set_rejected.stderr).contains("new-argv-secret"));
    h.ok(
        &h.workdir_a,
        &[
            "env",
            "add",
            "SHSHELF_TEST_PLAIN",
            "hello-env",
            "--profile",
            "default",
        ],
    );
    h.ok(
        &h.workdir_a,
        &[
            "alias",
            "add",
            "sh_common",
            "echo common_ok",
            "--shell",
            "sh",
        ],
    );
    h.ok(
        &h.workdir_a,
        &["alias", "add", "sh_bash", "echo bash_ok", "--shell", "bash"],
    );
    h.ok(
        &h.workdir_a,
        &["alias", "add", "sh_zsh", "echo zsh_ok", "--shell", "zsh"],
    );
    h.ok(
        &h.workdir_a,
        &[
            "compose",
            "import",
            &stack.display().to_string(),
            "--category",
            "infra",
        ],
    );

    // Query from a completely different working directory (workdir_b).
    let env_list = h.ok(&h.workdir_b, &["env", "list"]);
    assert!(env_list.contains("••••••••"));
    assert!(!env_list.contains("s3cr3t-value"));
    let env_revealed = h.ok(&h.workdir_b, &["env", "list", "--reveal"]);
    assert!(env_revealed.contains("s3cr3t-value"));

    let services = h.ok(&h.workdir_b, &["compose", "services", "demo-stack"]);
    assert!(services.contains("api"));
    assert!(services.contains("redis"));

    let status = h.ok(&h.workdir_b, &["workspace", "status"]);
    assert!(status.contains("Schema:   v2"));

    // Export env.sh & aliases.sh and verify 0600 permissions on Unix.
    h.ok(&h.workdir_b, &["--export-env"]);
    h.ok(&h.workdir_b, &["alias", "export"]);

    let bkp_out = h.ok(&h.workdir_b, &["backup", "create", "--label", "it"]);
    let snap_id = bkp_out
        .lines()
        .find_map(|l| l.strip_prefix("已创建备份: "))
        .expect("backup id printed")
        .trim()
        .to_string();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for p in [
            h.workspace.join("store/assets.json"),
            h.workspace.join("store/index.json"),
            h.workspace.join("env.sh"),
            h.workspace.join("aliases.sh"),
            h.workspace
                .join("backups")
                .join(&snap_id)
                .join("assets.json"),
        ] {
            let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
            assert_eq!(
                mode,
                0o600,
                "{} should be 0600, got {:o}",
                p.display(),
                mode
            );
        }
    }

    // Delete alias, preview restore, ensure restore without --yes fails, then restore with --yes.
    h.ok(&h.workdir_b, &["alias", "rm", "sh_common", "--shell", "sh"]);
    let preview = h.ok(&h.workdir_b, &["backup", "preview", &snap_id]);
    assert!(preview.contains("+1 新增"));
    assert!(
        !h.run_in(&h.workdir_b, &["backup", "restore", &snap_id])
            .status
            .success()
    );
    h.ok(&h.workdir_b, &["backup", "restore", &snap_id, "--yes"]);

    let aliases_after = h.ok(&h.workdir_b, &["alias", "list"]);
    assert!(aliases_after.contains("sh_common"));
}

#[cfg(unix)]
#[test]
fn shell_integration_works_in_bash_and_zsh_when_available() {
    let h = Harness::new("shell-int");

    let script = h.workdir_a.join("sayhi.sh");
    std::fs::write(&script, "#!/usr/bin/env bash\necho FROM_MANAGED_SCRIPT\n").unwrap();
    h.ok(
        &h.workdir_a,
        &["script", "import", &script.display().to_string()],
    );
    h.ok(
        &h.workdir_a,
        &[
            "env",
            "add",
            "SHSHELF_SHELL_VAR",
            "val_ok",
            "--profile",
            "default",
        ],
    );
    h.ok(
        &h.workdir_a,
        &[
            "alias",
            "add",
            "al_common",
            "echo COMMON_ALIAS",
            "--shell",
            "sh",
        ],
    );
    h.ok(
        &h.workdir_a,
        &[
            "alias",
            "add",
            "al_bash",
            "echo BASH_ONLY",
            "--shell",
            "bash",
        ],
    );
    h.ok(
        &h.workdir_a,
        &["alias", "add", "al_zsh", "echo ZSH_ONLY", "--shell", "zsh"],
    );
    h.ok(&h.workdir_a, &["--export-env"]);
    h.ok(&h.workdir_a, &["alias", "export"]);

    let env_sh = h.workspace.join("env.sh");
    let aliases_sh = h.workspace.join("aliases.sh");

    // Verify in bash (enable expand_aliases; use newlines so bash expands
    // aliases defined by `source` on subsequent lines).
    let bash_script = format!(
        "shopt -s expand_aliases\nsource '{}'\nsource '{}'\necho VAR=$SHSHELF_SHELL_VAR\nsayhi\nal_common\nal_bash\nif alias al_zsh >/dev/null 2>&1; then echo ZSH_LEAKED; else echo ZSH_SKIPPED; fi\n",
        env_sh.display(),
        aliases_sh.display()
    );
    let out = Command::new("bash")
        .args(["-c", &bash_script])
        .output()
        .expect("bash should be available on Linux");
    assert!(
        out.status.success(),
        "bash failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("VAR=val_ok"), "stdout: {stdout}");
    assert!(stdout.contains("FROM_MANAGED_SCRIPT"), "stdout: {stdout}");
    assert!(stdout.contains("COMMON_ALIAS"), "stdout: {stdout}");
    assert!(stdout.contains("BASH_ONLY"), "stdout: {stdout}");
    assert!(stdout.contains("ZSH_SKIPPED"), "stdout: {stdout}");

    // Also verify in zsh if installed on the host / CI runner.
    // `zsh -c` parses its whole script before running `source`, so use `eval`
    // to exercise alias expansion after `aliases.sh` has been sourced.
    if Command::new("zsh").arg("--version").output().is_ok() {
        let zsh_script = format!(
            "source '{}'\nsource '{}'\necho VAR=$SHSHELF_SHELL_VAR\neval 'al_common'\neval 'al_zsh'\nif alias al_bash >/dev/null 2>&1; then echo BASH_LEAKED; else echo BASH_SKIPPED; fi\n",
            env_sh.display(),
            aliases_sh.display()
        );
        let zout = Command::new("zsh")
            .args(["-c", &zsh_script])
            .output()
            .unwrap();
        assert!(
            zout.status.success(),
            "zsh failed: {}",
            String::from_utf8_lossy(&zout.stderr)
        );
        let zstdout = String::from_utf8_lossy(&zout.stdout);
        assert!(zstdout.contains("VAR=val_ok"), "zstdout: {zstdout}");
        assert!(zstdout.contains("COMMON_ALIAS"), "zstdout: {zstdout}");
        assert!(zstdout.contains("ZSH_ONLY"), "zstdout: {zstdout}");
        assert!(zstdout.contains("BASH_SKIPPED"), "zstdout: {zstdout}");
    }

    // Also verify in Fish when installed on the host / CI runner (COMP-03).
    if Command::new("fish").arg("--version").output().is_ok() {
        h.ok(
            &h.workdir_a,
            &[
                "alias",
                "add",
                "al_fish",
                "echo FISH_ONLY",
                "--shell",
                "fish",
            ],
        );
        h.ok(&h.workdir_a, &["--export-fish"]);
        h.ok(&h.workdir_a, &["profile", "init"]);
        let init_fish = h.workspace.join("init.fish");
        let fish_script = format!(
            "source '{}'\necho VAR=$SHSHELF_SHELL_VAR\nsayhi\nal_common\nal_fish\nshshelf-reload\nif functions -q al_bash; echo BASH_LEAKED; else; echo BASH_SKIPPED; end\n",
            init_fish.display()
        );
        let fout = Command::new("fish")
            .args(["-c", &fish_script])
            .output()
            .unwrap();
        assert!(
            fout.status.success(),
            "fish failed: {}",
            String::from_utf8_lossy(&fout.stderr)
        );
        let fstdout = String::from_utf8_lossy(&fout.stdout);
        assert!(fstdout.contains("VAR=val_ok"), "fstdout: {fstdout}");
        assert!(
            fstdout.contains("FROM_MANAGED_SCRIPT"),
            "fstdout: {fstdout}"
        );
        assert!(fstdout.contains("COMMON_ALIAS"), "fstdout: {fstdout}");
        assert!(fstdout.contains("FISH_ONLY"), "fstdout: {fstdout}");
        assert!(fstdout.contains("BASH_SKIPPED"), "fstdout: {fstdout}");
    }
}

#[test]
fn legacy_v1_store_is_migrated_and_preserved_via_cli() {
    let h = Harness::new("legacy-migrate");
    let legacy_json = r#"{
      "version": 1,
      "entries": {
        "script:/opt/old/backup.sh": {
          "note": "旧版备份备注",
          "tags": ["legacy"],
          "favorite": true
        }
      },
      "profiles": [
        { "name": "dev", "vars": [{ "key": "ENV_NAME", "value": "dev", "enabled": true }] }
      ],
      "active_profile": "dev"
    }"#;
    std::fs::write(&h.legacy_store, legacy_json).unwrap();

    let status = h.ok(&h.workdir_a, &["workspace", "status"]);
    assert!(status.contains("Schema:   v2"));
    assert!(status.contains("Profiles: 1"));
    assert!(h.workspace.join("store/assets.json").is_file());
    // Original legacy store file must remain untouched.
    assert_eq!(
        std::fs::read_to_string(&h.legacy_store).unwrap(),
        legacy_json
    );
    // Automatic pre-migration backup must exist.
    let list = h.ok(&h.workdir_a, &["backup", "list"]);
    assert!(list.contains("legacy"));
}

#[test]
fn profile_diff_init_doctor_fish_secret_and_plugin_work_end_to_end() {
    let h = Harness::new("v110-features");

    // Profile diff + secret masking
    h.ok(
        &h.workdir_a,
        &["env", "add", "HOST", "localhost", "--profile", "dev"],
    );
    h.ok(
        &h.workdir_a,
        &["env", "add", "HOST", "prod.local", "--profile", "prod"],
    );
    h.ok_with_stdin(
        &h.workdir_a,
        &[
            "env",
            "add",
            "API_KEY",
            "--profile",
            "prod",
            "--secret",
            "--stdin",
        ],
        "secret-val\n",
    );
    let diff = h.ok(&h.workdir_a, &["profile", "diff", "dev", "prod"]);
    assert!(diff.contains("~ HOST: localhost -> prod.local"));
    assert!(diff.contains("+ API_KEY=••••••••"));
    assert!(!diff.contains("secret-val"));

    // Profile status & shell loader init (bash/zsh + fish)
    let status = h.ok(&h.workdir_a, &["profile", "status"]);
    assert!(status.contains("目标 Profile"));
    h.ok(&h.workdir_a, &["profile", "init"]);
    assert!(h.workspace.join("init.sh").is_file());
    assert!(h.workspace.join("init.fish").is_file());

    // Fish alias + --export-fish
    h.ok(
        &h.workdir_a,
        &["alias", "add", "fll", "ls -la", "--shell", "fish"],
    );
    h.ok(&h.workdir_a, &["--export-fish"]);
    let afish = std::fs::read_to_string(h.workspace.join("aliases.fish")).unwrap();
    assert!(afish.contains("alias fll 'ls -la'"));

    // Unified doctor across assets
    let doc = h.ok(&h.workdir_a, &["doctor", "--update"]);
    assert!(doc.contains("健康检查完成"));

    // Keyring status (must never crash even in headless CI)
    let sec = h.ok(&h.workdir_a, &["secret", "status"]);
    assert!(sec.contains("系统密钥环后端"));

    // Plaintext secret value on CLI argv must be rejected (SEC-01)
    let bad_sec = h.run_in(&h.workdir_a, &["secret", "set", "API_KEY", "plain-on-argv"]);
    assert!(!bad_sec.status.success());
    let bad_stderr = String::from_utf8_lossy(&bad_sec.stderr);
    assert!(
        bad_stderr.contains("禁止通过命令行参数传递明文"),
        "stderr: {bad_stderr}"
    );

    // Built-in themes
    let tlist = h.ok(&h.workdir_a, &["theme", "list"]);
    assert!(tlist.contains("tokyo-night"));
    assert!(tlist.contains("catppuccin-mocha"));
    h.ok(&h.workdir_a, &["theme", "set", "nord"]);
    let tlist2 = h.ok(&h.workdir_a, &["theme", "list"]);
    assert!(tlist2.contains("● nord"));

    // Built-in languages (default zh, switchable to en)
    let llist = h.ok(&h.workdir_a, &["lang", "list"]);
    assert!(llist.contains("● zh"));
    assert!(llist.contains("English"));
    h.ok(&h.workdir_a, &["lang", "set", "en"]);
    let llist2 = h.ok(&h.workdir_a, &["lang", "list"]);
    assert!(llist2.contains("● en"));

    // Workspace plugin discovery & execution
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let plug = h.workspace.join("plugins/shshelf-echo-ws");
        std::fs::create_dir_all(plug.parent().unwrap()).unwrap();
        std::fs::write(
            &plug,
            "#!/bin/sh\necho PLUGIN_WS=$SHSHELF_WORKSPACE ARG=$1\n",
        )
        .unwrap();
        let mut perm = std::fs::metadata(&plug).unwrap().permissions();
        perm.set_mode(0o755);
        std::fs::set_permissions(&plug, perm).unwrap();

        let plist = h.ok(&h.workdir_a, &["plugin", "list"]);
        assert!(plist.contains("echo-ws"));
        // First run of untrusted plugin in non-interactive mode must be denied (SEC-05)
        assert!(
            !h.run_in(&h.workdir_a, &["plugin", "run", "echo-ws", "hello"])
                .status
                .success()
        );
        // Explicit --trust approves and runs it
        let prun = h.ok(
            &h.workdir_a,
            &["plugin", "run", "echo-ws", "--trust", "hello"],
        );
        assert!(prun.contains("ARG=hello"));
        // Subsequent run succeeds without --trust
        let prun2 = h.ok(&h.workdir_a, &["plugin", "run", "echo-ws", "again"]);
        assert!(prun2.contains("ARG=again"));
        // Execution history is persisted
        let phist = h.ok(&h.workdir_a, &["plugin", "history"]);
        assert!(phist.contains("echo-ws"));
        // Verify reports trusted status and SHA-256
        let pverify = h.ok(&h.workdir_a, &["plugin", "verify", "echo-ws"]);
        assert!(pverify.contains("SHA-256:"));
        assert!(pverify.contains("已信任"));
        // Untrust revokes trust and blocks subsequent non-interactive execution
        h.ok(&h.workdir_a, &["plugin", "untrust", "echo-ws"]);
        assert!(
            !h.run_in(&h.workdir_a, &["plugin", "run", "echo-ws", "after-untrust"])
                .status
                .success()
        );
        // Re-trust without running via `plugin trust --yes`, then run succeeds
        h.ok(&h.workdir_a, &["plugin", "trust", "echo-ws", "--yes"]);
        let prun3 = h.ok(&h.workdir_a, &["plugin", "run", "echo-ws", "retrusted"]);
        assert!(prun3.contains("ARG=retrusted"));
        // Tampering with plugin content invalidates trust, fails `verify`, and blocks execution
        std::fs::write(&plug, "#!/bin/sh\necho TAMPERED\n").unwrap();
        assert!(
            !h.run_in(&h.workdir_a, &["plugin", "verify", "echo-ws"])
                .status
                .success()
        );
        assert!(
            !h.run_in(&h.workdir_a, &["plugin", "run", "echo-ws", "again"])
                .status
                .success()
        );
    }
}
