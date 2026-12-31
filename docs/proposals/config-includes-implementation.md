# Configuration includes: implementation notes

Notes for contributors who implement
[configuration includes](config-includes.md). The proposal describes the
behavior and can be reviewed without this page.

## Pitfalls

These are the parts where the obvious approach would be wrong.

- **Optional `repos`.** Only a project config with a non-empty `includes` may leave
  `repos` out. Every other config keeps today's "missing field" error.
  `render_updated_toml_config` also expects `[[repos]]` to exist, so `prek update`
  has to accept a file without it.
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
  index has no entry for them.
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
- Leaving out `repos` works with a non-empty `includes` and is still an error
  without one.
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
