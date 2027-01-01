# Configuration includes: implementation notes

Notes for contributors who implement
[configuration includes](config-includes.md). The proposal describes the
behavior and can be reviewed without this page. Names in the code refer to `prek`
0.6.2.

## Pitfalls

Details that are easy to get wrong:

- **Optional `repos`.** Only a project config with a non-empty `includes` may leave
  `repos` out. Every other config keeps today's "missing field" error.
- **Reading Git includes.** A committed symlink must not redirect the read outside
  the repository. Read the file from Git objects (`git ls-tree`, then
  `git cat-file`), not from the working tree. The store may not have a local ref for
  `rev`, so look the file up in `HEAD`.
- **Cloning Git includes.** Included files have to be read before the hook
  repositories in them are known, so cloning takes two passes. `prek run` already
  holds the store's write lock at that point, so call `clone_repos` on that guard.
  `resolve_repos` takes the lock itself and would wait forever. It is the right
  choice for `validate-config`, which does not hold the lock.
- **`{config_dir}`.** It is taken from the project today. Included hooks need the
  folder of the file that lists them, which for a Git include is inside the clone.
- **`rev` in YAML.** `prek update` matches `rev` lines to hook repositories by
  counting them, so a Git include makes it fail with a count mismatch. It has to
  find the `rev` written in each entry of `repos` and `includes` instead. Counting
  has to stay for configs without Git includes, because it also handles a `rev` that
  comes from a merge key (`<<: *shared`). With Git includes, it cannot tell which
  line belongs to which section, so an entry without its own `rev` line is an error.
  This limit can be lifted later by following anchors to the line that defines them.
- **`rev` in TOML.** `toml_revision_spans` already finds each `rev` by its entry, but
  only looks at `repos` and requires it to exist. It has to cover `includes` too. The
  existing "Put `rev` on its own line" error then also works for includes.
- **Cache key in CI.** `prek cache config-hash` gives `prek-action` its cache key and
  only reads project configs. It has to add the content of local includes.
  Otherwise, CI keeps restoring a cache without the environments that a changed
  include needs, and rebuilds them on every run. Git includes are covered by the
  `rev` in the project config.
- **Missing files.** `Error::warn_parse_error` ignores `NotFound` so that a
  missing project config stays quiet. Include errors need their own type, or a
  missing include would be ignored too.
- **Staged check.** A local include in the repository must be tracked and have no
  unstaged changes. `check_configs_staged` compares config paths with the unstaged
  paths from `git::worktree_status`, so includes can use the same list. For a file
  behind a symlink, Git lists the real file, so compare the resolved path as well as
  the path in the config. Untracked files are not in the list and need a separate
  check. Skip files that belong to another repository, such as a submodule. A
  symlinked directory that is pointed somewhere else is not noticed.
- **Meta hooks.** `check-hooks-apply` and `check-useless-excludes` load configs
  while hooks are already running. An include error there fails only that hook,
  and the other hooks still report their results.
- **Schema.** Editors need a schema for included files as well as the new
  `includes` key in `prek.schema.json`.

## Rollout

The work can land as four PRs. Any of them may end up in a release before the next
one, so each has to be safe on its own:

1. Find YAML `rev` values by entry in `prek update`, with no visible change.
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
- `{config_dir}` is the folder of the file that lists the hook, for both kinds of
  includes and for hooks in the project config.
- `validate-config` skips an uncached Git include with a warning and clones it with
  `--full`.
- The staged check catches a local include that is untracked or edited, also
  behind a symlink. It accepts files outside the repository and in a submodule.
- A Git include cannot read outside its repository, whether through `..` or a
  symlink. It works when `rev` is a tag, a branch, or a commit SHA.
- `prek update` changes the right `rev`, wherever `includes` appears in the file,
  and never edits an included file. Anchors that do not affect a `rev` do not get
  in the way, and an inherited `rev` next to a Git include is an error.
- `prek update --freeze` never leaves an include unfrozen without an error.
- `prek cache config-hash` changes when a local include changes.
- `prek cache gc` keeps every clone and environment that included hooks use.
