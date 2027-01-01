# Configuration includes

`includes` lets a project reuse hooks that are defined in another file:

```yaml
includes:
  - ci/hooks/base.yaml
  - repo: https://github.com/org/prek-shared
    rev: v1.4.0
    path: python.yaml
```

An included file is a reusable list of hooks, not another project config:

- Its hooks run before the project's own hooks, in the order the files are listed.
- The project's settings, such as `exclude`, apply to every included hook.
- It cannot change project settings or include other files.
- A hook may only be defined in one file. Duplicates are errors.

!!! warning

    `pre-commit` and older versions of `prek` do not know `includes`. If the config
    also has `repos`, they print a warning and **run without the included hooks**, so
    a CI job can pass without checking anything. See
    [Compatibility](#compatibility).

This proposal covers local files and files in Git repositories.
[HTTPS includes](config-includes-https.md) are a separate, later proposal.
Contributors can find more detail in the
[implementation notes](config-includes-implementation.md).

Tracking issue: [j178/prek#1238](https://github.com/j178/prek/issues/1238).

## Motivation

An organization with many repositories tends to copy the same hook list into
each of them. Every new hook, changed argument, or `rev` bump is then repeated
everywhere, and the copies drift. Projects inside one monorepo can have the same
problem on a smaller scale.

With a shared file, each repository replaces its copy with one entry:

|  | Today | With a Git include |
| -- | -- | -- |
| Shared hooks live in | every repository | one repository |
| Adding a shared hook | edit every config | edit the shared file, then bump one `rev` per repository |
| Bumping five hook `rev`s | five lines per repository | one line per repository |
| Seeing which version a repository uses | compare the lists | read the include's `rev` |

A Git include does not remove the per-repository bump. That is deliberate: the
hooks a repository runs only change through a commit to that repository.

## Using includes

`includes` is an optional top-level list in the project config.

=== "prek.toml"

    ```toml
    includes = [
      "ci/hooks/base.yaml",
      { repo = "https://github.com/org/prek-shared", rev = "v1.4.0", path = "python.yaml" },
    ]
    ```

=== ".pre-commit-config.yaml"

    ```yaml
    includes:
      - ci/hooks/base.yaml
      - repo: https://github.com/org/prek-shared
        rev: v1.4.0
        path: python.yaml
    ```

|  | Local file | Git repository |
| -- | -- | -- |
| Use it for | projects in one repository | many repositories, public or private |
| Written as | a path | a table with `repo`, `rev`, and `path` |
| Path is relative to | the config file that lists it | the root of that repository, and cannot leave it |
| Changes when | the file is edited | `rev` is changed |
| Works offline | always | once cloned |

- `repo` and `rev` accept the same values as for a hook repository.
- Local paths can also be absolute or start with `~`.
- Files ending in `.toml` are read as TOML. All others are read as YAML.
- A local file can also be written as a table, `path: ci/hooks/base.yaml`. In TOML,
  this is the form to use in `[[includes]]` tables.
- In `pyproject.toml` and `Cargo.toml`, `includes` goes into the same table as the
  other `prek` settings, for example `[tool.prek]`.
- URLs are not supported as strings. The error suggests a Git include.
- A local file in the same repository must be tracked and have no unstaged changes
  when `prek` checks staged files, like the project config. This makes sure that a
  commit contains the hooks that checked it. Files outside the repository or in a
  submodule are not checked, because the commit does not contain them.

### Leaving out `repos`

A project that only uses included hooks can leave out `repos`, which is otherwise
required. This is also the safest form, because `pre-commit` and older versions of
`prek` then refuse to run instead of skipping the hooks.

### Choosing a `rev`

- Use a release tag for normal version management. It is easy to read, and
  `prek update` moves it to the newest release.
- Use a full commit SHA when every machine must run exactly the same content,
  because a tag can be moved. `prek update --freeze` writes one.
- Avoid branches. An existing clone does not follow them, so machines can end up
  with different content.

In each case, review the diff of the shared file when `rev` changes.

## Writing a shared file

A shared file uses the familiar `repos` format:

```yaml
# python.yaml in https://github.com/org/prek-shared
repos:
  - repo: https://github.com/astral-sh/ruff-pre-commit
    rev: v0.16.0
    hooks:
      - id: ruff-check
      - id: ruff-format
```

To publish it, validate the file and tag a release:

```console
$ prek validate-config --include --full python.yaml
$ git tag v1.4.0
$ git push origin main v1.4.0
```

`--include` is a new flag that checks the file in its role as an included file.
Without it, `validate-config` accepts project settings that every consumer would
then reject. The existing `--full` flag also checks hooks from repositories that
are not cached yet.

Projects adopt a release by changing `rev`, by hand or with `prek update`. These
changes can break a project that adopts them, so mention them in release notes:

- Adding a hook, because the project may already define one with the same `id`.
- Renaming or removing a hook, because projects may refer to it in `SKIP` or in
  scripts.
- Raising `minimum_prek_version`.
- Moving or renaming the file.

### Allowed keys

| Key | In an included file |
| -- | -- |
| `repos` | Required. Same format as in a project config. |
| `priorities` | Allowed. Names are resolved within the file that defines the hook. |
| `minimum_prek_version` | Allowed, and enforced as usual. |
| `ci`, `minimum_pre_commit_version`, `x-*` | Ignored, as in a project config. |
| `includes` | Error. Includes cannot be nested. |
| Any other project setting, such as `exclude` or `default_stages` | Error. |

Project settings are errors because both alternatives are surprising. Ignoring
`exclude: ^vendor/` would run the hooks on vendored code. Applying it would let
one include change how unrelated hooks behave.

`pyproject.toml` and `Cargo.toml` cannot be included, because the settings in them
configure their own project.

### Paths

| Path | Starts from |
| -- | -- |
| A relative path in `entry` or `args` | the **project** |
| `{config_dir}` in `entry` or `args` | the folder of the **shared file** |
| A relative `repo:` path | the folder of the **shared file** |

Suppose `service/.pre-commit-config.yaml` includes `../shared/base.yaml`:

```yaml
# shared/base.yaml
repos:
  - repo: local
    hooks:
      - id: lint
        name: Lint
        language: system
        entry: ./scripts/lint.sh                # service/scripts/lint.sh
      - id: license
        name: License headers
        language: system
        entry: "{config_dir}/check-license.sh"  # shared/check-license.sh
  - repo: ../hook-repo                          # hook-repo, next to shared
    rev: v1.0.0
    hooks:
      - id: format
```

`{config_dir}` already exists and is the folder of the config file. With includes,
it is the folder of the file that lists the hook. A shared file can therefore ship
its own scripts and rule files. In a Git include, they are read from the cached
clone, so hooks must not write there.

In a Git include, `repo:` cannot be a filesystem path or a `file://` URL, because
the shared file cannot know the layout of the machine that uses it.

## How hooks are combined

### Order and priorities

Hooks run in the order their files are listed, followed by the project's own
`repos`. A hook without a `priority` gets one from its position in this combined
list.

**Updating an include can therefore change the order of hooks.** Adding a hook to
a shared file moves every later position up by one. Hooks without a `priority` keep
their relative order, but a hook with a fixed number may now run earlier than
before, or at the same time as another hook. In a project that sets any
`priority`, set one on every hook whose order matters.

Two files may use the same priority name for different numbers. The resulting
numbers are compared across the whole project, as they are today.

### Duplicate hooks

Every hook `id` and `alias` must be unique across the project config and its
includes. This keeps `prek run <hook>` and `SKIP` unambiguous, and it prevents a
project from running two versions of a hook by accident:

```text
error: Hook `ruff-check` is defined in more than one configuration file of project `.`:
  - `python.yaml` in `https://github.com/org/prek-shared` at `v1.4.0`
  - `.pre-commit-config.yaml`
hint: Remove one of the definitions, or stop including the file that contains it.
```

A project cannot override or leave out an included hook. If two includes define
the same hook, one of the shared files has to change, or the project has to stop
including one of them.

Some cases are not duplicates:

- The same hook repeated within one file, because existing configs do that.
- The same hook in different projects of a workspace.
- An `alias` that comes only from a hook repository's manifest. Checking it would
  require cloning repositories that the run does not need.

## Commands

| Command | With includes |
| -- | -- |
| `prek run`, `list`, `exec`, `prepare-hooks` | Included hooks are treated like the project's own. |
| `prek install` | Does not read includes, except with the existing `--prepare-hooks` flag. |
| `prek validate-config` | Also checks included files and duplicate hooks. Git includes that are not cached are skipped with a warning, unless `--full` is used. |
| `prek update` | Updates the `rev` of Git includes. Does not edit included files. |
| `prek cache gc` | Keeps everything that included hooks use. Never clones. |
| Shell completion | Offers included hooks that are available without cloning. |
| `prek util yaml-to-toml` | Converts the `includes` list. |

### Hooks that need another Git hook installed

A shared file can contain a `commit-msg` or `pre-push` hook. `prek install` only
installs `pre-commit` unless the project sets `default_install_hook_types`, so
that hook would never run, and the project's own config would give no clue why.

`prek run` therefore warns when an included hook's `stages` match none of the
types in `default_install_hook_types`, which defaults to `pre-commit`. Hooks in
the `manual` stage are exempt:

```text
warning: Hook `conventional-commit` from `ci/hooks/base.yaml` only runs in the `commit-msg` stage, which this project does not install
hint: Add `commit-msg` to `default_install_hook_types` in `.pre-commit-config.yaml`, then run `prek install`.
```

### Updating

`prek update` treats a Git include like a hook repository. Tag filters,
cooldowns, `--freeze`, `--repo`, and the other options work the same way. A new
revision is accepted only if `path` still exists there and is a valid included
file.

Hook repositories declared in a local include are not updated along with the
project. `prek update` says so and prints the command that does it:

```text
warning: `ci/hooks/base.yaml` declares 3 remote repositories that were not updated
hint: Run `prek update --config ci/hooks/base.yaml` to update them.
```

That command already works today. It does not use the `update` settings of the
project config, so options such as `--freeze` have to be passed again or set in
the user-level configuration.

`prek update` stops with an error when it cannot edit a `rev`:

- **YAML.** In a config with Git includes, every `rev` must be on its own line in the
  entry it belongs to. It cannot come from a merge key or an alias. Anchors used
  for anything else are fine.
- **TOML with `--freeze`.** `rev` must be on its own line, as it must be for hook
  repositories today. Write the Git include as an `[[includes]]` table.

## When something goes wrong

| Problem | Result |
| -- | -- |
| An entry has an unknown key or is a URL string | Error |
| Local file is missing or not a regular file | Error |
| Included file is invalid, contains a forbidden key, or is a `pyproject.toml` or `Cargo.toml` | Error |
| Git repository cannot be cloned | Error |
| Git repository was cloned before and is now unreachable | Works, using the existing clone |
| `path` does not exist at `rev` | Error |
| The same file is included twice | Error |
| Two files define the same hook | Error |
| A local file in this repository is untracked or has unstaged changes | Error when checking staged files |
| An included hook needs a Git hook that is not installed | Warning |
| The config has the unknown key `include` | The usual unused-key warning, which also suggests `includes` |

An error stops the command before any hook runs. Only projects selected for the
run are checked, so a broken include in one project does not block another.

The exceptions are `check-hooks-apply` and `check-useless-excludes`, which read
config files while hooks are running. If such a config belongs to a project
outside the run and has a broken include, only that hook fails.

## Compatibility

Configs without `includes` behave exactly as before. `pre-commit` and older
versions of `prek` react to `includes` as follows:

| Project config | `pre-commit` | Older `prek` |
| -- | -- | -- |
| `includes` without `repos` | Fails | Fails |
| `includes` and `repos` | Warns and **skips included hooks** | Warns and **skips included hooks** |
| The same, with `minimum_prek_version` | Warns and **skips included hooks** | Fails and asks to upgrade |

A project that needs its own hooks as well can move them into a local include and
leave out `repos`. Otherwise, it should set `minimum_prek_version` and make sure
that CI runs `prek`. The reference documentation will start with this.

Tools that read the project config to update hook repositories will not see the
ones declared in included files.

## Security

An included file can run any command, so adding an include means trusting whoever
controls it, as with a hook repository. `docs/security.md` will cover includes and
repeat the advice in [Choosing a `rev`](#choosing-a-rev).

## Alternatives considered

- **A hook repository.** This already shares hook definitions, but each project
  still has to list every hook and its arguments. It also cannot bundle hooks
  from several repositories.
- **The workspace root config.** In a monorepo, hooks in the root config already
  run on files in subprojects. That is simpler when the hooks can run from the
  root. Includes help when they must run in each project's directory, or when only
  some projects want them.
- **A shared config with `prek -c`.** This replaces the project's config instead of
  adding to it, and the file has to be on the machine already.
- **Copying files with a sync tool.** This works with `pre-commit` too, but it
  needs extra tooling and leaves a full copy to review in every repository.
- **Git includes only.** Projects in one repository would have to reference their
  own repository at an older revision, so a change to the shared file could not
  be tested in the commit that makes it.
- **HTTPS includes first.** HTTPS needs a cache, expiry rules, and a policy for
  outages. Git includes reuse the existing clones and credentials.

## Decisions to confirm

This document assumes the recommended answers. They are worth confirming now,
because some of them are hard to change once people depend on them.

1. **Should a project be able to leave out an included hook?**
   *Recommendation:* not in the first version. With local files and fixed `rev`s,
   a conflict only appears in the commit that causes it, so nobody is surprised
   later. It should exist before HTTPS includes do.
2. **Should included hooks run before or after the project's own?**
   *Recommendation:* before, which matches reading the file from top to bottom.
   Running them after would keep the project's implicit priorities stable.
3. **Should project settings in an included file be errors or warnings?**
   *Recommendation:* errors. Warnings would allow including an existing full
   config, but its hooks could then behave differently without anyone noticing.
4. **Should `repos` become optional when `includes` is present?**
   *Recommendation:* yes. Requiring `repos: []` would make `pre-commit` pass
   without running anything.
5. **Should `{config_dir}` mean the folder of the shared file or of the project?**
   *Recommendation:* the shared file, so that it can ship its own scripts and rule
   files. Relative paths already cover files in the project.

## Not included in this proposal

- Changing the arguments or files of an included hook.
- Nested includes.
- Settings that apply only to the hooks of one include.
- Includes in `.pre-commit-hooks.yaml`.
- Updating included files as part of a plain `prek update`.
