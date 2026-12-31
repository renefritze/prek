# Configuration includes

`includes` lets a project reuse hooks that are defined in another file:

```yaml
includes:
  - ci/hooks/base.yaml
  - repo: https://github.com/org/prek-shared
    rev: v1.4.0
    path: python.yaml

repos: []
```

Included hooks run first, as if they were written in this file. The project's
own settings, such as `exclude`, apply to them. If two files define the same
hook, `prek` stops with an error.

This proposal covers local files and files in Git repositories. Files fetched
over HTTPS are a separate, later proposal:
[HTTPS includes](config-includes-https.md).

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
Automatic propagation without a commit is the main reason to consider HTTPS
includes later.

## Choosing a source

|  | Local file | Git repository |
| -- | -- | -- |
| Use it for | projects in one repository | many repositories, public or private |
| Changes when | the file is edited | `rev` is changed |
| Works offline | always | once cloned |
| Fixed to exact content by | the project's own history | a full commit SHA as `rev` |

## Configuration

`includes` is an optional top-level list in the project configuration.

=== ".pre-commit-config.yaml"

    ```yaml
    includes:
      - ci/hooks/base.yaml
      - path: ../shared/rust.yaml
      - repo: https://github.com/org/prek-shared
        rev: v1.4.0
        path: python.yaml
    ```

=== "prek.toml"

    ```toml
    includes = [
      "ci/hooks/base.yaml",
      { path = "../shared/rust.yaml" },
      { repo = "https://github.com/org/prek-shared", rev = "v1.4.0", path = "python.yaml" },
    ]
    ```

| Source | Written as | Rules |
| -- | -- | -- |
| Local file | a string, or a table with `path` | The path is relative to the config file that lists it. Absolute paths and a leading `~` also work. |
| Git repository | a table with `repo`, `rev`, and `path` | `repo` and `rev` accept the same values as for a hook repository. `path` is relative to the root of that repository and cannot leave it. |

- Files ending in `.toml` are read as TOML. All others are read as YAML.
- In TOML, `[[includes]]` tables mean the same as the inline list. TOML does not
  allow both in one file, and `[[includes]]` has no string form, so local files
  need `path = "..."` there.
- Unknown keys in an entry are errors, so a typo cannot change what is included.
- A string containing `://` is an error. This keeps URLs free for a later
  version.

`repos` stays required. A project that only uses included hooks writes
`repos: []`.

If a config has the unknown key `include`, the existing unused-key warning also
suggests `includes`.

## Included files

An included file looks like a normal config with fewer keys:

| Key | In an included file |
| -- | -- |
| `repos` | Required. Same format as in a project config. |
| `priorities` | Allowed. The names are only visible inside this file. |
| `minimum_prek_version` | Allowed, and enforced as usual. |
| `ci`, `minimum_pre_commit_version`, `x-*` | Ignored, as in a project config. |
| `includes` | Error. Includes cannot be nested. |
| Any other project setting, such as `exclude` or `default_stages` | Error. |

Project settings are errors because both alternatives are surprising. Ignoring
`exclude: ^vendor/` would run the hooks on vendored code. Applying it would let
one include change how unrelated hooks behave.

Included hooks behave as if they were written in the project's config. In
particular, `entry: ./scripts/lint.sh` in a `repo: local` hook refers to the
**project's** `scripts/lint.sh`, not to a script next to the included file.

A relative `repo:` path in a local include is resolved from the included file.
In a Git include, `repo:` cannot be a filesystem path or a `file://` URL,
because a shared file cannot know the layout of the machine that uses it.

Authors can check a shared file with a new flag:

```console
$ prek validate-config --include python.yaml
```

Without the flag, `validate-config` treats the file as a project config and
accepts settings that every consumer would then reject.

## How files are combined

### Order

Hooks run in the order the includes are listed, followed by the hooks in the
project's own `repos`.

A hook without a `priority` gets one from its position in this combined list.
Adding a hook to an include therefore shifts the implicit priorities of all hooks
after it. When order matters, set an explicit `priority`.

### Priorities

Priority names are looked up in the file that defines the hook. Two files may
use the same name for different numbers. The resulting numbers are compared
across the whole project, as they are today.

### Settings

The project's top-level settings apply to every hook, including included ones.

### Duplicate hooks

A hook `id` or `alias` may only be used in one file. This keeps
`prek run <hook>` and `SKIP` unambiguous, and it prevents a project from running
two versions of a hook by accident:

```text
error: Hook `ruff` is defined in more than one configuration file of project `.`:
  - `python.yaml` in `https://github.com/org/prek-shared` at `v1.4.0`
  - `.pre-commit-config.yaml`
hint: Remove one of the definitions, or stop including the file that contains it.
```

- Repeating a hook within one file stays allowed, because existing configs do
  that.
- Different projects in a workspace may use the same hooks.
- The check looks at every configured hook, not only the selected ones, so
  `prek run ruff` and `prek run` report the same errors.
- An `alias` that comes only from a hook repository's manifest is not checked.
  Doing so would require cloning repositories that the run does not need.

## Commands

| Command | With includes |
| -- | -- |
| `prek run`, `list`, `exec`, `prepare-hooks` | Included hooks are treated like the project's own. |
| `prek install` | Does not read includes, except with the existing `--prepare-hooks` flag. Only the project config decides which Git hooks are installed. |
| `prek validate-config` | Also checks included files and duplicate hooks. Clones Git includes if needed. |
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

## When something goes wrong

| Problem | Result |
| -- | -- |
| An entry has an unknown key, or a string contains `://` | Error |
| Local file is missing or not a regular file | Error |
| Included file is invalid or contains a forbidden key | Error |
| Git repository cannot be cloned | Error |
| Git repository was cloned before and is now unreachable | Works, using the existing clone |
| `path` does not exist at `rev` | Error |
| The same file is included twice, or a config includes itself | Error |
| Two files define the same hook | Error |
| A local include in this repository has unstaged changes or is untracked | Error, like an unstaged project config |
| An included hook needs a Git hook that is not installed | Warning |

An error stops the command before any hook runs. Only projects selected for the
run are checked, so a broken include in one project does not block another.

## Security

An included file can run any command, so adding an include means trusting whoever
controls it. This is the same trust as adding a hook repository. A tag can be
moved to different content, and a branch changes over time. Use a full commit
SHA, for example through `prek update --freeze`, when every machine must run
exactly the same thing. `docs/security.md` will say this, and will recommend
reviewing the diff of the shared file when its `rev` changes.

## Compatibility

Configs without `includes` behave exactly as before.

`pre-commit` and older versions of `prek` do not know `includes`. They print a
warning and carry on **without the included hooks**, so a CI job that runs
`pre-commit` can pass without checking anything. The reference documentation will
put this first and recommend setting `minimum_prek_version`, which makes older
versions of `prek` fail instead. Nothing equivalent exists for `pre-commit`.

Tools that read the project config to update hook repositories will not see the
ones declared in included files.

## Alternatives considered

- **A hook repository.** This already shares hook definitions, but each project
  still has to list every hook and its arguments. It also cannot bundle hooks
  from several repositories.
- **The workspace root config.** In a monorepo, hooks in the root config already
  run on files in subprojects. That is simpler when the hooks can run from the
  root. Includes help when they must run in each project's directory, or when only
  some projects want them.
- **Copying files with a sync tool.** This works with `pre-commit` too, but it
  needs extra tooling and leaves a full copy to review in every repository.
- **Git includes only.** Projects in one repository would have to reference their
  own repository at an older revision, so a change to the shared file could not
  be tested in the commit that makes it.
- **HTTPS includes first.** HTTPS needs a cache, expiry rules, and a policy for
  outages. Git includes reuse the existing clones and credentials.

## Open questions

The rest of this document assumes the recommended answers.

1. **Should a project be able to leave out an included hook?** Without this, two
   shared files that both contain `check-yaml` cannot be used together.
   *Recommendation:* not in the first version. With local files and fixed `rev`s,
   a conflict only appears in the commit that causes it, so nobody is surprised
   later. It should exist before HTTPS includes do.
2. **Should included hooks run before or after the project's own?**
   *Recommendation:* before, which matches reading the file from top to bottom.
   Running them after would keep the project's implicit priorities stable.
3. **Should project settings in an included file be errors or warnings?**
   *Recommendation:* errors. Warnings would allow including an existing full
   config, but its hooks could then behave differently without anyone noticing.

## Not included in this proposal

- Changing the arguments or files of an included hook.
- Nested includes.
- Settings that apply only to the hooks of one include.
- Includes in `.pre-commit-hooks.yaml`.
- Updating included files as part of a plain `prek update`.

## Implementation notes

These are the parts where the obvious approach would be wrong.

- **Reading Git includes.** Clones are shared with hook repositories through
  `Store::clone_repos`, after removing duplicates. The file is read from Git
  objects (`git ls-tree`, then `git cat-file`), not from the working tree, so a
  committed symlink cannot point outside the repository. Store clones check out
  `FETCH_HEAD` and have no local ref for `rev`, so the lookup uses `HEAD`.
  `validate-config` does not use the store today and has to take the store lock
  before it clones.
- **`rev` lines in `prek update`.** The updater matches `rev` lines to hook
  repositories by counting them, so a Git include makes it fail with a count
  mismatch. It has to locate `rev` values by section instead. For YAML files with
  anchors or merge keys, where a `rev` can live anywhere, the counting approach
  stays in use. Such a file cannot be updated if it also has a Git include, and
  the error says so.
- **`--freeze` in inline TOML tables.** In a one-line `{ ... }`, the `# frozen:`
  comment would swallow the closing brace. To keep this simple, `--freeze` leaves
  every include written as an inline table unchanged, with a warning that suggests
  `[[includes]]`. Without `--freeze`, inline tables are updated normally.
- **Missing files.** `Error::warn_parse_error` ignores `NotFound` so that a
  missing project config stays quiet. Include errors need their own type, or a
  missing include would be ignored too.
- **Staged check.** `git::files_not_staged` does not report untracked files, so
  local includes also need a check that they are in the index. Includes reached
  through a symlink or inside a submodule are not checked, because the outer
  index has no entry for them. The reference documentation will mention this.
- **Meta hooks.** `check-hooks-apply` and `check-useless-excludes` load configs
  while hooks are already running. An include error there fails only that hook.
- **Schema.** Editors need a schema for included files as well as the new
  `includes` key in `prek.schema.json`.

## Rollout

The work can land in four steps that are each useful or safe on their own:

1. Locate `rev` values by section in `prek update`, with no visible change.
2. `includes` with local files, and `validate-config --include`. An entry with
   `repo` is an error that says it is not supported yet.
3. Git includes. `prek update` leaves their `rev` unchanged and says so.
4. `prek update` for Git includes.

## What the tests must cover

Each step brings its own tests. These are the risks that matter most:

- Configs without `includes` behave as before, including the output of
  `prek update`.
- A missing or invalid include is always reported, and no hook runs.
- Duplicate hooks give the same error whichever hooks are selected. Repeating a
  hook within one file still works.
- Priority names are looked up in the file that defines the hook.
- An edited or untracked local include is caught by the staged check.
- A Git include cannot read outside its repository, whether through `..` or a
  symlink. It works when `rev` is a tag, a branch, or a commit SHA.
- `prek update` changes the right `rev`, wherever `includes` appears in the file,
  and never edits an included file.
- `prek cache gc` keeps every clone and environment that included hooks use.
