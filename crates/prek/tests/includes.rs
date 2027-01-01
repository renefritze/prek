//! Hooks that a project config takes from other files with `includes`.

use assert_cmd::assert::OutputAssertExt;
use prek_consts::{PRE_COMMIT_CONFIG_YAML, PREK_TOML};

use crate::common::{TestEnv, TestRepo, cmd_snapshot, snapshot};

mod common;

/// A shared file with one hook that prints its arguments.
fn echo_file(id: &str) -> String {
    indoc::formatdoc! {r"
        repos:
          - repo: local
            hooks:
              - id: {id}
                name: {id}
                language: system
                entry: echo from-{id}
                always_run: true
                pass_filenames: false
                verbose: true
    "}
}

/// Create a repository whose releases contain `python.yaml`, with one hook per release.
fn shared_repo(context: &TestEnv, releases: &[(&str, &str)]) -> TestRepo {
    let mut repo = context.create_repo("shared");
    for (day, (tag, hook)) in (1..).zip(releases) {
        repo = repo.with_file("python.yaml", echo_file(hook));
        release(&repo, tag, day);
    }
    repo
}

/// Commit and tag all files on a fixed past day. `prek update` picks the newest tag by its
/// time in seconds, so releases created by a fast test would otherwise count as equally new.
fn release(repo: &TestRepo, tag: &str, day: u8) {
    repo.git().add(".");
    for args in [["commit", "-m", tag].as_slice(), &["tag", tag, "-m", tag]] {
        repo.git()
            .command()
            .args(args)
            .env("GIT_COMMITTER_DATE", format!("2024-01-{day:02}T00:00:00Z"))
            .assert()
            .success();
    }
}

fn source(repo: &TestRepo) -> String {
    repo.path().to_string_lossy().replace('\\', "/")
}

/// Included hooks run first, in the order of the files. Each file resolves its own priority
/// names and its own `{config_dir}`, while commands run in the project.
#[test]
fn local_files() {
    let context = TestEnv::new()
        .with_files([
            (
                "service/prek.toml",
                indoc::indoc! {r#"
                    includes = ["../shared/base.yaml", { path = "local.toml" }]
                    priorities = { first = 30 }

                    [[repos]]
                    repo = "local"
                    hooks = [{ id = "own", name = "own", language = "system", entry = "echo", args = ["{config_dir}"], priority = "first", always_run = true, pass_filenames = false, verbose = true }]
                "#},
            ),
            (
                "service/local.toml",
                indoc::indoc! {r#"
                    priorities = { first = 20 }

                    [[repos]]
                    repo = "local"
                    hooks = [{ id = "toml", name = "toml", language = "system", entry = "git rev-parse --show-prefix", priority = "first", always_run = true, pass_filenames = false, verbose = true }]
                "#},
            ),
            (
                "shared/base.yaml",
                indoc::indoc! {r#"
                    minimum_prek_version: "0.1.0"
                    priorities:
                      first: 10
                    repos:
                      - repo: local
                        hooks:
                          - id: yaml
                            name: yaml
                            language: system
                            entry: echo
                            args: ["{config_dir}"]
                            priority: first
                            always_run: true
                            pass_filenames: false
                            verbose: true
                "#},
            ),
        ])
        .init_git();

    cmd_snapshot!(context, context.run().arg("--cd").arg("service"), @"
    success: true
    exit_code: 0
    ----- stdout -----
    yaml.....................................................................Passed
    - hook id: yaml
    - duration: [TIME]

      [TEMP_DIR]/shared
    toml.....................................................................Passed
    - hook id: toml
    - duration: [TIME]

      service/
    own......................................................................Passed
    - hook id: own
    - duration: [TIME]

      [TEMP_DIR]/service

    ----- stderr -----
    ");
}

/// `repos` is optional only in a project that includes a file.
#[test]
fn optional_repos() {
    let context = TestEnv::new()
        .with_file("base.yaml", echo_file("base"))
        .with_config("includes: [base.yaml]\n")
        .init_git();
    cmd_snapshot!(context, context.list(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    .:base

    ----- stderr -----
    ");

    context.write_config("fail_fast: true\n");
    cmd_snapshot!(context, context.validate_config().arg(PRE_COMMIT_CONFIG_YAML), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `.pre-commit-config.yaml`
      caused by: error: line 1 column 1: missing field `repos`
     --> <input>:1:1
      |
    1 | fail_fast: true
      | ^ missing field `repos`
    ");

    context.write_config("includes: []\n");
    cmd_snapshot!(context, context.validate_config().arg(PRE_COMMIT_CONFIG_YAML), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `.pre-commit-config.yaml`
      caused by: error: line 1 column 1: missing field `repos`
     --> <input>:1:1
      |
    1 | includes: []
      | ^ missing field `repos`
    ");

    context.write_file(PREK_TOML, "fail_fast = true\n");
    cmd_snapshot!(context, context.validate_config().arg(PREK_TOML), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `prek.toml`
      caused by: TOML parse error at line 1, column 1
      |
    1 | fail_fast = true
      | ^
    missing field `repos`
    ");

    context.write_config("includes: [base.yaml]\n");
    context.write_file("base.yaml", "priorities: {first: 1}\n");
    cmd_snapshot!(context, context.validate_config().arg(PRE_COMMIT_CONFIG_YAML), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to validate hooks in `.pre-commit-config.yaml`
      caused by: Failed to load included file `base.yaml`
      caused by: Failed to parse `base.yaml`
      caused by: error: line 1 column 1: missing field `repos`
     --> <input>:1:1
      |
    1 | priorities: {first: 1}
      | ^ missing field `repos`
    ");
}

/// A mistake in an `includes` entry is an error that points to the entry.
#[test]
fn invalid_entries() {
    let context = TestEnv::new().with_file("base.yaml", echo_file("base"));
    let validate = |include: &str| {
        context.write_config(format!("includes:\n  - {include}\n"));
        let mut command = context.validate_config();
        command.arg(PRE_COMMIT_CONFIG_YAML);
        command
    };

    cmd_snapshot!(context, validate("https://example.com/base.yaml"), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `.pre-commit-config.yaml`
      caused by: error: line 2 column 5: `https://example.com/base.yaml` is a URL, not a local path. To include a file from a Git repository, set `repo`, `rev`, and `path`
     --> <input>:2:5
      |
    1 | includes:
    2 |   - https://example.com/base.yaml
      |     ^ `https://example.com/base.yaml` is a URL, not a local path. To include a file from a Git repository, set `repo`, `rev`, and `path`
    ");
    cmd_snapshot!(context, validate("{path: base.yaml, sha256: abc}"), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `.pre-commit-config.yaml`
      caused by: error: line 2 column 23: unknown field `sha256`, expected one of `repo`, `rev`, `path`
     --> <input>:2:23
      |
    1 | includes:
    2 |   - {path: base.yaml, sha256: abc}
      |                       ^ unknown field `sha256`, expected one of `repo`, `rev`, `path`
    ");
    cmd_snapshot!(context, validate("{repo: https://example.com/shared, path: base.yaml}"), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `.pre-commit-config.yaml`
      caused by: error: line 2 column 5: missing field `rev`
     --> <input>:2:5
      |
    1 | includes:
    2 |   - {repo: https://example.com/shared, path: base.yaml}
      |     ^ missing field `rev`
    ");
    cmd_snapshot!(context, validate("{rev: v1.0.0, path: base.yaml}"), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `.pre-commit-config.yaml`
      caused by: error: line 2 column 5: missing field `repo`
     --> <input>:2:5
      |
    1 | includes:
    2 |   - {rev: v1.0.0, path: base.yaml}
      |     ^ missing field `repo`
    ");
    cmd_snapshot!(context, validate("{repo: local, rev: v1.0.0, path: base.yaml}"), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `.pre-commit-config.yaml`
      caused by: error: line 2 column 5: `local` is not a Git repository. Leave out `repo` to include a local file
     --> <input>:2:5
      |
    1 | includes:
    2 |   - {repo: local, rev: v1.0.0, path: base.yaml}
      |     ^ `local` is not a Git repository. Leave out `repo` to include a local file
    ");
    cmd_snapshot!(context, validate("{repo: https://example.com/shared, rev: v1.0.0, path: a/../../base.yaml}"), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `.pre-commit-config.yaml`
      caused by: error: line 2 column 5: `path` must name a file inside the repository, relative to its root
     --> <input>:2:5
      |
    1 | includes:
    2 |   - {repo: https://example.com/shared, rev: v1.0.0, path: a/../../bas…
      |     ^ `path` must name a file inside the repository, relative to its root
    ");
    cmd_snapshot!(context, validate("{repo: https://example.com/shared, rev: v1.0.0, path: /etc/passwd}"), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to parse `.pre-commit-config.yaml`
      caused by: error: line 2 column 5: `path` must name a file inside the repository, relative to its root
     --> <input>:2:5
      |
    1 | includes:
    2 |   - {repo: https://example.com/shared, rev: v1.0.0, path: /etc/passwd…
      |     ^ `path` must name a file inside the repository, relative to its root
    ");
}

/// Every problem with an included file stops the run, even if only another hook is selected.
#[test]
fn invalid_files() {
    let context = TestEnv::new()
        // Windows reports a different error if the whole folder is missing.
        .with_file("ci/README.md", "")
        .with_config(format!("includes: [ci/base.yaml]\n{}", echo_file("own")))
        .init_git();
    let run = || {
        let mut command = context.run();
        command.args(["own", "--all-files"]);
        command
    };

    cmd_snapshot!(context, run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `ci/base.yaml`
      caused by: failed to query resolved metadata `[TEMP_DIR]/ci/base.yaml`: No such file or directory (os error 2)
    ");

    context.write_file("ci/base.yaml", "repos: {}\n");
    cmd_snapshot!(context, run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `ci/base.yaml`
      caused by: Failed to parse `ci/base.yaml`
      caused by: error: line 1 column 8: expected sequence start
     --> <input>:1:8
      |
    1 | repos: {}
      |        ^ expected sequence start
    ");

    context.write_file("ci/base.yaml", "exclude: ^vendor/\nrepos: []\n");
    cmd_snapshot!(context, run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `ci/base.yaml`
      caused by: `exclude` is a project setting and is not allowed in an included file. Set it in the project configuration instead
    ");

    context.write_file("ci/base.yaml", "includes: [other.yaml]\n");
    cmd_snapshot!(context, run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `ci/base.yaml`
      caused by: `includes` is not allowed in an included file, because includes cannot be nested
    ");

    context.write_config(format!("includes: [ci]\n{}", echo_file("own")));
    cmd_snapshot!(context, run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `ci`
      caused by: Not a regular file
    ");

    context.write_file("ci/pyproject.toml", "[tool.prek]\nrepos = []\n");
    context.write_config(format!(
        "includes: [ci/pyproject.toml]\n{}",
        echo_file("own")
    ));
    cmd_snapshot!(context, run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `ci/pyproject.toml`
      caused by: `ci/pyproject.toml` cannot be included, because its settings configure its own project
    ");

    context.write_file("ci/base.yaml", echo_file("base"));
    context.write_config("includes: [ci/base.yaml, ci/../ci/base.yaml]\n");
    cmd_snapshot!(context, run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Included file `ci/base.yaml` is listed more than once in `.pre-commit-config.yaml`
    ");
}

/// Keys without an effect are reported for the file that contains them. The singular
/// `include` is an easy mistake, so its warning names the right key.
#[test]
fn unused_keys() {
    let context = TestEnv::new()
        .with_file(
            "base.yaml",
            format!("x-anchor: 1\nci: {{}}\ntypo: 1\n{}", echo_file("base")),
        )
        .with_config("include: [other.yaml]\nincludes: [base.yaml]\n")
        .init_git();

    cmd_snapshot!(context, context.list(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    .:base

    ----- stderr -----
    warning: Ignored unexpected keys in `.pre-commit-config.yaml`: `include`
    hint: Use `includes` to add hooks from other files
    warning: Ignored unexpected keys in `base.yaml`: `typo`
    ");
}

/// A hook can repeat within one file, but not across files. The selected hooks make no
/// difference, and an alias counts like an ID.
#[test]
fn duplicate_hooks() {
    let repeated = format!(
        "{}{}",
        echo_file("lint"),
        &echo_file("lint")["repos:\n".len()..]
    );
    let context = TestEnv::new()
        .with_file("base.yaml", &repeated)
        .with_config(format!("includes: [base.yaml]\n{}", echo_file("own")))
        .init_git();
    cmd_snapshot!(context, context.list(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    .:lint
    .:lint
    .:own

    ----- stderr -----
    ");

    context.write_config(format!(
        "includes: [base.yaml]\n{}        alias: lint\n",
        echo_file("own")
    ));
    cmd_snapshot!(context, context.run().args(["own", "--all-files"]), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Hook `lint` is defined in more than one configuration file of project `.`:
      - `base.yaml`
      - `.pre-commit-config.yaml`
    hint: Remove one of the definitions, or stop including the file that contains it.
    ");
}

/// A broken include only affects its own project, and `prek install` does not read includes.
#[test]
fn unselected_project() {
    let context = TestEnv::new()
        .with_config(echo_file("root"))
        .with_project_config("broken", "includes: [missing.yaml]\n")
        .init_git();

    cmd_snapshot!(context, context.run().args([":root", "--skip", "broken/"]), @"
    success: true
    exit_code: 0
    ----- stdout -----
    root.....................................................................Passed
    - hook id: root
    - duration: [TIME]

      from-root

    ----- stderr -----
    ");
    cmd_snapshot!(context, context.run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `broken/missing.yaml`
      caused by: failed to query resolved metadata `[TEMP_DIR]/broken/missing.yaml`: No such file or directory (os error 2)
    ");
    context
        .install()
        .arg("--cd")
        .arg("broken")
        .assert()
        .success();
}

/// A commit must contain the hooks that checked it, so a local include has to be tracked and
/// unmodified. Running on all files does not have this restriction.
#[test]
fn staged_files() {
    let context = TestEnv::new()
        .with_config("includes: [ci/base.yaml]\n")
        .init_git();
    context.write_file("ci/base.yaml", echo_file("base"));
    cmd_snapshot!(context, context.run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Configuration file `ci/base.yaml` is not staged. Stage it with `git add` and try again
    ");
    context.run().arg("--all-files").assert().success();

    context.git().add(".");
    context.run().assert().success();

    context.write_file("ci/base.yaml", echo_file("edited"));
    cmd_snapshot!(context, context.run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Configuration file `ci/base.yaml` is not staged. Stage it with `git add` and try again
    ");
}

/// Git tracks a symlink and its target separately. Edits to the target count, and so does a
/// link that is not committed.
#[cfg(unix)]
#[test]
fn staged_files_behind_symlinks() -> anyhow::Result<()> {
    let context = TestEnv::new()
        .with_file("real/base.yaml", echo_file("base"))
        .with_config("includes: [link.yaml, dir/other.yaml]\n")
        .with_file("real/other.yaml", echo_file("other"))
        .init_git();
    fs_err::os::unix::fs::symlink("real", context.child("dir"))?;
    fs_err::os::unix::fs::symlink("dir/base.yaml", context.child("link.yaml"))?;
    cmd_snapshot!(context, context.run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Configuration file `link.yaml` is not staged. Stage it with `git add` and try again
    ");

    context.git().add(".");
    context.run().assert().success();

    context.write_file("real/base.yaml", echo_file("edited"));
    context.write_file("real/other.yaml", echo_file("edited-other"));
    cmd_snapshot!(context, context.run(), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: The following configuration files are not staged. Stage them with `git add` and try again:
      - `real/base.yaml`
      - `real/other.yaml`
    ");
    Ok(())
}

/// A commit does not contain files of a nested repository or files outside the repository,
/// so those are never reported as unstaged.
#[test]
fn files_of_other_repositories_are_not_staged() {
    let context = TestEnv::new()
        .with_config("includes: [nested/base.yaml, ../outside.yaml]\n")
        .init_git();
    context.write_file("nested/base.yaml", echo_file("nested"));
    context.write_file("../outside.yaml", echo_file("outside"));
    context.git_at(context.child("nested")).init();

    context.run().assert().success();
}

/// A tag, a branch, and a commit all work as `rev`. Files shipped next to the included file
/// are available through `{config_dir}`.
#[test]
fn git_repository() -> anyhow::Result<()> {
    let context = TestEnv::new()
        .with_filter(r"repos/[a-f0-9]{16}", "repos/[REPO]")
        .with_filter(r"[a-f0-9]{40}", "[COMMIT]")
        .init_git();
    let shared = context
        .create_repo("shared")
        .with_file(
            "hooks/python.yaml",
            indoc::indoc! {r#"
                repos:
                  - repo: local
                    hooks:
                      - id: data
                        name: data
                        language: system
                        entry: cat
                        args: ["{config_dir}/data.txt"]
                        always_run: true
                        pass_filenames: false
                        verbose: true
            "#},
        )
        .with_file("hooks/data.txt", "shipped with the include\n");
    let commit = {
        shared
            .git()
            .add(".")
            .commit("Release")
            .tag("v1.0.0")
            .branch("stable");
        shared.git().rev_parse("HEAD")?
    };

    for rev in ["v1.0.0", "stable", &commit] {
        context.write_config(format!(
            "includes: [{{repo: {}, rev: {rev}, path: ./hooks/python.yaml}}]\n",
            source(&shared)
        ));
        context.git().add(".");
        let output = context.run().assert().success().get_output().stdout.clone();
        assert!(String::from_utf8(output)?.contains("shipped with the include"));
    }

    // The clone is enough from now on.
    fs_err::remove_dir_all(shared.path())?;
    cmd_snapshot!(context, context.run(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    data.....................................................................Passed
    - hook id: data
    - duration: [TIME]

      shipped with the include

    ----- stderr -----
    ");
    Ok(())
}

/// A file must exist at `rev`, be a regular file, and only use hook repositories that are
/// available everywhere.
#[test]
fn invalid_git_files() {
    let context = TestEnv::new().init_git();
    let shared = context
        .create_repo("shared")
        .with_file("dir/file.txt", "")
        .with_file(
            "sibling.yaml",
            "repos: [{repo: ../hooks, rev: v1.0.0, hooks: []}]\n",
        )
        .with_file(
            "file-url.yaml",
            "repos: [{repo: 'file:///hooks', rev: v1.0.0, hooks: []}]\n",
        );
    let repo = shared.build();
    let run = |path: &str| {
        context.write_config(format!(
            "includes: [{{repo: {repo}, rev: v1.0.0, path: {path}}}]\n"
        ));
        let mut command = context.run();
        command.arg("--all-files");
        command
    };

    cmd_snapshot!(context, run("missing.yaml"), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `missing.yaml` in `[HOME]/test-repos/shared` at `v1.0.0`
      caused by: `missing.yaml` does not exist in this revision
    ");
    cmd_snapshot!(context, run("dir"), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `dir` in `[HOME]/test-repos/shared` at `v1.0.0`
      caused by: `dir` is not a regular file
    ");
    cmd_snapshot!(context, run("sibling.yaml"), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `sibling.yaml` in `[HOME]/test-repos/shared` at `v1.0.0`
      caused by: `repo: ../hooks` is a filesystem path. A file in a Git repository can only use hook repositories that are available on every machine
    ");
    cmd_snapshot!(context, run("file-url.yaml"), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `file-url.yaml` in `[HOME]/test-repos/shared` at `v1.0.0`
      caused by: `repo: file:///hooks` is a filesystem path. A file in a Git repository can only use hook repositories that are available on every machine
    ");
}

/// A committed symlink could point to any file on the machine, so it is never followed.
#[cfg(unix)]
#[test]
fn git_symlinks() -> anyhow::Result<()> {
    let context = TestEnv::new()
        .with_file("secret/base.yaml", echo_file("secret"))
        .init_git();
    let shared = context.create_repo("shared");
    fs_err::os::unix::fs::symlink(
        context.child("secret/base.yaml"),
        shared.path().join("link.yaml"),
    )?;
    fs_err::os::unix::fs::symlink(context.child("secret"), shared.path().join("dir"))?;
    let repo = shared.build();

    let run = |path: &str| {
        context.write_config(format!(
            "includes: [{{repo: {repo}, rev: v1.0.0, path: {path}}}]\n"
        ));
        let mut command = context.run();
        command.arg("--all-files");
        command
    };
    cmd_snapshot!(context, run("link.yaml"), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `link.yaml` in `[HOME]/test-repos/shared` at `v1.0.0`
      caused by: `link.yaml` is not a regular file
    ");
    cmd_snapshot!(context, run("dir/base.yaml"), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to init hooks
      caused by: Failed to load included file `dir/base.yaml` in `[HOME]/test-repos/shared` at `v1.0.0`
      caused by: `dir/base.yaml` does not exist in this revision
    ");
    Ok(())
}

/// Validation works offline by default. `--full` clones the missing include and then also
/// finds the duplicate hook in it.
#[test]
fn validate_config() {
    let context = TestEnv::new();
    let repo = source(&shared_repo(&context, &[("v1.0.0", "shared")]));
    context.write_config(format!(
        "includes: [{{repo: {repo}, rev: v1.0.0, path: python.yaml}}]\n{}",
        echo_file("shared")
    ));

    cmd_snapshot!(context, context.validate_config().arg(PRE_COMMIT_CONFIG_YAML), @"
    success: true
    exit_code: 0
    ----- stdout -----

    ----- stderr -----
    warning: Skipped included files from 1 uncached repository in `.pre-commit-config.yaml`. Use `--full` to validate it.
    success: All configs are valid
    ");
    cmd_snapshot!(context, context.validate_config().args(["--full", PRE_COMMIT_CONFIG_YAML]), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to validate hooks in `.pre-commit-config.yaml`
      caused by: Hook `shared` is defined in more than one configuration file of project `.`:
      - `python.yaml` in `[HOME]/test-repos/shared` at `v1.0.0`
      - `.pre-commit-config.yaml`
    hint: Remove one of the definitions, or stop including the file that contains it.
    ");
}

/// `--include` applies the rules for included files, which a project config may break.
#[test]
fn validate_included_file() {
    let context = TestEnv::new().with_files([
        ("valid.yaml", echo_file("base")),
        (
            "invalid.yaml",
            format!("fail_fast: true\n{}", echo_file("base")),
        ),
        ("pyproject.toml", "[tool.prek]\nrepos = []\n".to_owned()),
    ]);

    context
        .validate_config()
        .args(["valid.yaml", "invalid.yaml", "pyproject.toml"])
        .assert()
        .success();
    cmd_snapshot!(context, context.validate_config().args(["--include", "valid.yaml"]), @"
    success: true
    exit_code: 0
    ----- stdout -----

    ----- stderr -----
    success: All configs are valid
    ");
    cmd_snapshot!(context, context.validate_config().args(["--include", "invalid.yaml", "pyproject.toml"]), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    error: Failed to load included file `invalid.yaml`
      caused by: `fail_fast` is a project setting and is not allowed in an included file. Set it in the project configuration instead
    error: Failed to load included file `pyproject.toml`
      caused by: `pyproject.toml` cannot be included, because its settings configure its own project
    ");
}

/// An included hook for a stage that `prek install` skips would silently never run.
/// Configured and manual stages, and a stage that Git is running, are fine.
#[test]
fn uninstalled_stages() {
    let hook = |id: &str, stages: &str| {
        format!(
            "{}        stages: {stages}\n",
            &echo_file(id)["repos:\n".len()..]
        )
    };
    let context = TestEnv::new()
        .with_file(
            "base.yaml",
            format!(
                "repos:\n{}{}{}{}",
                hook("message", "[commit-msg]"),
                hook("remote", "[pre-push, post-merge]"),
                hook("on-demand", "[manual]"),
                hook("always", "[pre-commit, pre-push]"),
            ),
        )
        .with_file("message.txt", "message")
        .with_config("includes: [base.yaml]\n")
        .init_git();

    cmd_snapshot!(context, context.run(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    always...................................................................Passed
    - hook id: always
    - duration: [TIME]

      from-always

    ----- stderr -----
    warning: Hook `message` from `base.yaml` only runs in the `commit-msg` stage, which this project does not install
    hint: Add `commit-msg` to `default_install_hook_types` in `.pre-commit-config.yaml`, then run `prek install`.
    warning: Hook `remote` from `base.yaml` only runs in the `post-merge`, `pre-push` stages, which this project does not install
    hint: Add `post-merge` or `pre-push` to `default_install_hook_types` in `.pre-commit-config.yaml`, then run `prek install`.
    ");
    cmd_snapshot!(
        context,
        context.command().args(["hook-impl", "--hook-type=commit-msg", "--", "message.txt"]),
        @"
    success: true
    exit_code: 0
    ----- stdout -----
    message..................................................................Passed
    - hook id: message
    - duration: [TIME]

      from-message

    ----- stderr -----
    warning: Hook `remote` from `base.yaml` only runs in the `post-merge`, `pre-push` stages, which this project does not install
    hint: Add `post-merge` or `pre-push` to `default_install_hook_types` in `.pre-commit-config.yaml`, then run `prek install`.
    "
    );

    context.write_config(
        "default_install_hook_types: [commit-msg, pre-push]\nincludes: [base.yaml]\n",
    );
    cmd_snapshot!(context, context.run().args(["--all-files", "always"]), @"
    success: true
    exit_code: 0
    ----- stdout -----
    always...................................................................Passed
    - hook id: always
    - duration: [TIME]

      from-always

    ----- stderr -----
    ");
}

/// The checked config can belong to a project outside the run. Its broken include fails
/// these two hooks, while the others still report their results.
#[test]
fn meta_hooks() {
    let context = TestEnv::new()
        .with_file("file.txt", "")
        .with_file(
            "base.yaml",
            format!("{}        exclude: ^nothing$\n", echo_file("base")),
        )
        .with_file(PRE_COMMIT_CONFIG_YAML, "includes: [missing.yaml]\n")
        .with_file(
            PREK_TOML,
            indoc::indoc! {r#"
                includes = ["base.yaml"]

                [[repos]]
                repo = "meta"
                hooks = [
                  { id = "check-hooks-apply" },
                  { id = "check-useless-excludes" },
                  { id = "identity", files = "file.txt" },
                ]
            "#},
        )
        .init_git();

    cmd_snapshot!(context, context.run(), @"
    success: false
    exit_code: 1
    ----- stdout -----
    base.....................................................................Passed
    - hook id: base
    - duration: [TIME]

      from-base
    Check hooks apply........................................................Failed
    - hook id: check-hooks-apply
    - exit code: 1

      Failed to load included file `missing.yaml`: failed to query resolved metadata `[TEMP_DIR]/missing.yaml`: No such file or directory (os error 2)
    Check useless excludes...................................................Failed
    - hook id: check-useless-excludes
    - exit code: 1

      Failed to load included file `missing.yaml`: failed to query resolved metadata `[TEMP_DIR]/missing.yaml`: No such file or directory (os error 2)
      The exclude pattern `regex: ^nothing$` for `base` does not match any files
    identity.................................................................Passed
    - hook id: identity
    - duration: [TIME]

      file.txt

    ----- stderr -----
    warning: Multiple configuration files found (`prek.toml`, `.pre-commit-config.yaml`); using `[TEMP_DIR]/prek.toml`
    ");
}

/// A Git include is updated like a hook repository, wherever `includes` appears in the file.
/// Anchors that do not affect a `rev` do not get in the way. Local includes stay untouched,
/// and the output says how to update them.
#[test]
fn update() {
    let context = TestEnv::new();
    let repo = source(&shared_repo(
        &context,
        &[("v1.0.0", "one"), ("v1.1.0", "two")],
    ));
    let hooks = context
        .create_hook_repo(
            "hooks",
            "- {id: lint, name: lint, language: system, entry: lint}\n",
        )
        .build();
    let context = context
        .with_file(
            "ci/my base.yaml",
            format!("repos:\n  - repo: {hooks}\n    rev: v0.1.0\n    hooks:\n      - id: lint\n"),
        )
        .with_config(indoc::formatdoc! {r"
            x-files: &files ^src/
            repos:
              - repo: {hooks}
                rev: v0.1.0  # keep
                hooks:
                  - id: lint
                    files: *files
            includes:
              - ci/my base.yaml
              - repo: {repo}
                path: python.yaml
                rev: 'v1.0.0'"})
        .init_git();

    cmd_snapshot!(context, context.update(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    [HOME]/test-repos/shared
      updating rev `v1.0.0` -> `v1.1.0`

    [HOME]/test-repos/hooks
      updating rev `v0.1.0` -> `v1.0.0`

    ----- stderr -----
    warning: `ci/my base.yaml` declares 1 remote repository that was not updated
    hint: Run `prek update --config 'ci/my base.yaml'` to update it.
    ");
    snapshot!(context, context.read(PRE_COMMIT_CONFIG_YAML), @"
    x-files: &files ^src/
    repos:
      - repo: [HOME]/test-repos/hooks
        rev: v1.0.0  # keep
        hooks:
          - id: lint
            files: *files
    includes:
      - ci/my base.yaml
      - repo: [HOME]/test-repos/shared
        path: python.yaml
        rev: 'v1.1.0'
    ");
    context
        .command()
        .args(["update", "--config", "ci/my base.yaml"])
        .assert()
        .success();
    snapshot!(context, context.read("ci/my base.yaml"), @"
    repos:
      - repo: [HOME]/test-repos/hooks
        rev: v1.0.0
        hooks:
          - id: lint
    ");
}

/// `--freeze` writes the commit and a comment in both formats. In TOML, this needs the `rev`
/// on its own line, and an inline table is an error instead of an unfrozen include.
#[test]
fn update_freeze() {
    let context = TestEnv::new().with_filter(r"[a-f0-9]{40}", "[COMMIT]");
    let repo = source(&shared_repo(
        &context,
        &[("v1.0.0", "one"), ("v1.1.0", "two")],
    ));
    let context = context
        .with_config(format!(
            "includes:\n  - repo: {repo}\n    rev: v1.0.0\n    path: python.yaml\n"
        ))
        .with_file(
            "table.toml",
            format!("[[includes]]\nrepo = \"{repo}\"\nrev = \"v1.0.0\"\npath = \"python.yaml\"\n"),
        )
        .with_file(
            "inline.toml",
            format!(
                "includes = [{{ repo = \"{repo}\", rev = \"v1.0.0\", path = \"python.yaml\" }}]\n"
            ),
        )
        .init_git();
    let freeze = |config: &str| {
        let mut command = context.update();
        command.args(["--freeze", "--config", config]);
        command
    };

    freeze(PRE_COMMIT_CONFIG_YAML).assert().success();
    snapshot!(context, context.read(PRE_COMMIT_CONFIG_YAML), @"
    includes:
      - repo: [HOME]/test-repos/shared
        rev: [COMMIT]  # frozen: v1.1.0
        path: python.yaml
    ");
    freeze("table.toml").assert().success();
    snapshot!(context, context.read("table.toml"), @r#"
    [[includes]]
    repo = "[HOME]/test-repos/shared"
    rev = "[COMMIT]"  # frozen: v1.1.0
    path = "python.yaml"
    "#);
    cmd_snapshot!(context, freeze("inline.toml"), @"
    success: false
    exit_code: 2
    ----- stdout -----
    [HOME]/test-repos/shared
      updating rev `v1.0.0` -> `[COMMIT]` (frozen: v1.1.0)

    ----- stderr -----
    error: Put `rev` on its own line in `inline.toml` to add a frozen comment
    ");
}

/// A release without a usable file at `path` is not accepted.
#[test]
fn update_requires_included_file() {
    let context = TestEnv::new();
    let shared = shared_repo(&context, &[("v1.0.0", "one")])
        .with_file("python.yaml", format!("exclude: ^a$\n{}", echo_file("one")));
    release(&shared, "v2.0.0", 2);
    let repo = source(&shared);
    let context = context
        .with_config(indoc::formatdoc! {r"
            includes:
              - repo: {repo}
                rev: v1.0.0
                path: python.yaml
              - repo: {repo}
                rev: v1.0.0
                path: gone.yaml
        "})
        .init_git();

    cmd_snapshot!(context, context.update(), @"
    success: false
    exit_code: 1
    ----- stdout -----

    ----- stderr -----
    [HOME]/test-repos/shared
      line 3: update failed: Cannot update to rev `v2.0.0`, included file `python.yaml` is not usable: `exclude` is a project setting and is not allowed in an included file. Set it in the project configuration instead
      line 6: update failed: Cannot update to rev `v2.0.0`, included file `gone.yaml` is not usable: `gone.yaml` does not exist in this revision
    ");
}

/// Counting `rev` lines cannot tell sections apart, so next to a Git include every entry
/// needs a `rev` that can be edited in place.
#[test]
fn update_inherited_rev() {
    let context = TestEnv::new();
    let repo = source(&shared_repo(
        &context,
        &[("v1.0.0", "one"), ("v1.1.0", "two")],
    ));
    let context = context.init_git();

    let update = |entry: &str| {
        context.write_config(format!(
            "x-shared: &shared\n  rev: &rev v1.0.0\nincludes:\n  - repo: {repo}\n    path: python.yaml\n    {entry}\n"
        ));
        context.update()
    };
    cmd_snapshot!(context, update("<<: *shared"), @"
    success: false
    exit_code: 2
    ----- stdout -----

    ----- stderr -----
    error: Failed to read frozen references from `.pre-commit-config.yaml`
      caused by: Cannot find the `rev` of `[HOME]/test-repos/shared` in `.pre-commit-config.yaml`. In a configuration with Git includes, write each `rev` on its own line of the entry it belongs to, without anchors, aliases, or merge keys
    ");
    update("rev: *rev").assert().failure();
    update("rev: &other v1.0.0").assert().failure();
    update("rev:\n      v1.0.0").assert().failure();
    update("rev: v1.0.0").assert().success();
    snapshot!(context, context.read(PRE_COMMIT_CONFIG_YAML), @"
    x-shared: &shared
      rev: &rev v1.0.0
    includes:
      - repo: [HOME]/test-repos/shared
        path: python.yaml
        rev: v1.1.0
    ");
}

/// CI uses this hash as its cache key, so it has to change with the hooks of a local include.
#[test]
fn config_hash() {
    let context = TestEnv::new()
        .with_file("ci/base.yaml", echo_file("one"))
        .with_config("includes: [ci/base.yaml]\n")
        .init_git();
    let hash = || {
        let output = context.command().args(["cache", "config-hash"]).output();
        output
            .unwrap()
            .assert()
            .success()
            .get_output()
            .stdout
            .clone()
    };

    let initial = hash();
    assert_eq!(initial, hash());
    context.write_file("ci/base.yaml", echo_file("two"));
    assert_ne!(initial, hash());
}

/// Garbage collection keeps the clone of a Git include and the hook repositories of both
/// kinds of includes. It removes them once the config no longer uses them.
#[test]
fn garbage_collection() {
    let context = TestEnv::new().with_filter(r"\(\d+\.\d+ ?\w+\)", "([SIZE])");
    let manifest = "- {id: lint, name: lint, language: system, entry: 'true'}\n";
    let local_hooks = context.create_hook_repo("local-hooks", manifest).build();
    let git_hooks = context.create_hook_repo("git-hooks", manifest).build();
    let shared = context
        .create_repo("shared")
        .with_file(
            "git.yaml",
            "repos: [{repo: 'https://example.com/git-hooks', rev: v1.0.0, hooks: [{id: lint, alias: git}]}]\n",
        )
        .build();
    // An included file in a Git repository needs a URL, so let Git map one to the fixture.
    let git_config = context.home_dir().join("gitconfig");
    fs_err::write(
        &git_config,
        format!("[url \"{git_hooks}\"]\n\tinsteadOf = https://example.com/git-hooks\n"),
    )
    .unwrap();
    let context = context
        .with_file(
            "local.yaml",
            format!(
                "repos: [{{repo: {local_hooks}, rev: v1.0.0, hooks: [{{id: lint, alias: local}}]}}]\n"
            ),
        )
        .with_config(format!(
            "includes: [{{repo: {shared}, rev: v1.0.0, path: git.yaml}}]\n"
        ))
        .init_git();
    let run = || {
        context
            .run()
            .arg("--all-files")
            .env("GIT_CONFIG_GLOBAL", &git_config)
            .assert()
            .success();
    };
    let gc = || {
        let mut command = context.command();
        command.args(["cache", "gc"]);
        command
    };

    run();
    cmd_snapshot!(context, gc(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    Nothing to clean

    ----- stderr -----
    ");

    context.write_config("includes: [local.yaml]\n");
    run();
    cmd_snapshot!(context, gc(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    Removed 2 repos ([SIZE])

    ----- stderr -----
    ");

    context.write_config("repos: []\n");
    cmd_snapshot!(context, gc(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    Removed 1 repo ([SIZE])

    ----- stderr -----
    ");
}

/// Completion offers included hooks that need no clone.
#[test]
fn completion() {
    let context = TestEnv::new();
    let repo = source(&shared_repo(&context, &[("v1.0.0", "from-git")]));
    let context = context
        .with_file("base.yaml", echo_file("from-file"))
        .with_config(format!(
            "includes: [base.yaml, missing.yaml, {{repo: {repo}, rev: v1.0.0, path: python.yaml}}]\n"
        ))
        .init_git();
    let complete = || {
        let mut command = context.run();
        command
            .env("COMPLETE", "fish")
            .args(["--", "prek", "from-"]);
        command
    };

    cmd_snapshot!(context, complete(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    from-file	from-file

    ----- stderr -----
    ");

    context.write_file("missing.yaml", echo_file("found"));
    context.list().assert().success();
    cmd_snapshot!(context, complete(), @"
    success: true
    exit_code: 0
    ----- stdout -----
    from-file	from-file
    from-git	from-git

    ----- stderr -----
    ");
}

/// A list with a Git include becomes `[[includes]]` tables, which `prek update --freeze`
/// can edit. A list of plain paths stays a list.
#[test]
fn yaml_to_toml() {
    let context = TestEnv::new();
    let convert = |config: &str| {
        context.write_config(config);
        context
            .command()
            .args(["util", "yaml-to-toml", "--force"])
            .assert()
            .success();
        context.read(PREK_TOML)
    };

    snapshot!(context, convert("includes: [a.yaml, b.yaml]\nrepos: []\n"), @r#"
    # Configuration file for `prek`, a git hook framework written in Rust.
    # See https://prek.j178.dev for more information.
    #:schema https://www.schemastore.org/prek.json

    includes = [
      "a.yaml",
      "b.yaml"
      ]
    "#);
    snapshot!(context, convert("includes: [a.yaml, {repo: https://example.com/shared, rev: v1.0.0, path: b.yaml}]\nfail_fast: true\n"), @r#"
    # Configuration file for `prek`, a git hook framework written in Rust.
    # See https://prek.j178.dev for more information.
    #:schema https://www.schemastore.org/prek.json

    fail_fast = true

    [[includes]]
    path = "a.yaml"

    [[includes]]
    repo = "https://example.com/shared"
    rev = "v1.0.0"
    path = "b.yaml"
    "#);
}
