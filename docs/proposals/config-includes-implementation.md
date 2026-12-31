# Configuration includes: implementation notes

Notes for contributors who implement
[configuration includes](config-includes.md). The proposal describes the
behavior and can be reviewed without this page.

## Pitfalls

Details that are easy to get wrong:

- **Optional `repos`.** Only a project config with a non-empty `includes` may leave
  `repos` out. Every other config keeps today's "missing field" error.
  `render_updated_toml_config` also expects `[[repos]]` to exist, so `prek update`
  has to accept a file without it.
- **Reading Git includes.** A committed symlink must not redirect the read outside
  the repository. Read the file from Git objects (`git ls-tree`, then
  `git cat-file`), not from the working tree. Store clones check out `FETCH_HEAD`
  and have no local ref for `rev`, so look the file up in `HEAD`.
- **Cloning Git includes.** `Store::clone_repos` does not remove duplicates, so do
  that first, including those shared with hook repositories.
- **Store lock in `validate-config`.** The command does not use the store today. If a
  config has Git includes, it has to hold the store lock while it clones and reads
  them, as `prek run` does. Otherwise `prek cache gc` could remove a clone that is
  being read.
- **`rev` lines in `prek update`.** The updater matches `rev` lines to hook
  repositories by counting them, so a Git include makes it fail with a count
  mismatch. It has to find the `rev` written in each entry of `repos` and `includes`
  instead.
- **Inherited `rev` in YAML.** An entry can get its `rev` from a merge key
  (`<<: *shared`) or be an alias of a whole entry, so it has no `rev` line of its
  own. Counting handles the merge key case today, and has to stay as the fallback
  for configs without Git includes. With a Git include, counting cannot tell which
  line belongs to which section, so the update fails with an error. This limit can
  be lifted later by following anchors to the line that defines them.
- **`--freeze` in inline TOML tables.** In a one-line `{ ... }`, the `# frozen:`
  comment would swallow the closing brace. To keep this simple, `--freeze` leaves
  every Git include written as an inline table unchanged. The warning has to say
  that the include was not frozen, and suggest `[[includes]]`. Without `--freeze`,
  inline tables are updated normally.
- **Missing files.** `Error::warn_parse_error` ignores `NotFound` so that a
  missing project config stays quiet. Include errors need their own type, or a
  missing include would be ignored too.
- **Staged check.** A local include in the repository must be tracked and have no
  unstaged changes. `git::files_not_staged` does not report untracked files, so
  this needs a second check. It also reports nothing for a file behind a symlink,
  so check the resolved path as well as the path in the config. Skip files that
  belong to another repository, such as a submodule. A symlinked directory that is
  pointed somewhere else is not noticed.
- **Meta hooks.** `check-hooks-apply` and `check-useless-excludes` load configs
  while hooks are already running. An include error there fails only that hook,
  and the other hooks still report their results.
- **Schema.** Editors need a schema for included files as well as the new
  `includes` key in `prek.schema.json`.

## Rollout

The work can land as four PRs. Any of them may end up in a release before the next
one, so each has to be safe on its own:

1. Locate `rev` values by section in `prek update`, with no visible change.
2. `includes` with local files, and `validate-config --include`. An entry with
   `repo` is an error that says it is not supported yet.
3. Git includes. `prek update` leaves their `rev` unchanged and says that it has to
   be changed by hand for now.
4. `prek update` for Git includes.

## What the tests must cover

Each step brings its own tests. These are the risks that matter most:

- Configs without `includes` behave as before, including the output of
  `prek update`.
- Leaving out `repos` works with a non-empty `includes` and is still an error
  without one.
- A missing or invalid include is always reported, and no hook runs.
- An include error inside `check-hooks-apply` or `check-useless-excludes` fails only
  that hook.
- Duplicate hooks are reported regardless of which hooks the user selected to run.
  Repeating a hook within one file still works.
- Priority names are looked up in the file that defines the hook.
- The staged check catches a local include that is untracked or edited, also
  behind a symlink. It accepts files outside the repository and in a submodule.
- A Git include cannot read outside its repository, whether through `..` or a
  symlink. It works when `rev` is a tag, a branch, or a commit SHA.
- `prek update` changes the right `rev`, wherever `includes` appears in the file,
  and never edits an included file. Anchors that do not affect a `rev` do not get
  in the way, and an inherited `rev` next to a Git include is an error.
- `prek update --freeze` never leaves an include unfrozen without a warning.
- `prek cache gc` keeps every clone and environment that included hooks use.
