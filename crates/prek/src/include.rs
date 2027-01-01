//! Loading of the files that a project config lists in `includes`.

use std::path::{Path, PathBuf};

use anyhow::Context;
use itertools::Itertools;
use rustc_hash::{FxHashMap, FxHashSet};
use thiserror::Error;
use tracing::debug;

use crate::config::{self, Config, GitInclude, Include, RemoteRepoKey, Repo};
use crate::fs::Simplified;
use crate::git;
use crate::process::Cmd;
use crate::store::{self, Store};
use crate::warn_user_once;
use crate::workspace::Project;

/// Include errors are separate from [`config::Error`], whose "file not found" case is
/// deliberately silent when a project simply has no config.
#[derive(Debug, Error)]
pub(crate) enum Error {
    #[error("Failed to load included file {file}")]
    Load {
        file: String,
        #[source]
        error: anyhow::Error,
    },

    #[error("Included file {file} is listed more than once in `{config}`")]
    Repeated { file: String, config: String },

    #[error(
        "Hook `{hook}` is defined in more than one configuration file of project `{project}`:\n{files}\n\
         hint: Remove one of the definitions, or stop including the file that contains it."
    )]
    DuplicateHook {
        hook: String,
        project: String,
        files: String,
    },

    #[error(transparent)]
    Store(#[from] store::Error),
}

#[derive(Debug)]
pub(crate) struct IncludedFile {
    /// The quoted name for messages, such as `` `base.yaml` ``. For a Git include, it also
    /// names the repository and revision.
    pub(crate) name: String,
    /// The folder that `{config_dir}` refers to. For a Git include, it is inside the clone.
    pub(crate) dir: PathBuf,
    pub(crate) config: Config,
}

impl IncludedFile {
    /// Read a local file. `path` must be absolute.
    pub(crate) fn read_local(path: &Path) -> Result<Self, Error> {
        let name = format!("`{}`", path.user_display());
        let load = || {
            if !fs_err::metadata(path)?.is_file() {
                anyhow::bail!("Not a regular file");
            }
            let dir = path.parent().context("The file has no parent directory")?;
            Ok((dir.to_path_buf(), config::load_local_include(path)?))
        };
        match load() {
            Ok((dir, config)) => Ok(Self { name, dir, config }),
            Err(error) => Err(Error::Load { file: name, error }),
        }
    }

    /// Read a file from a completed checkout of the include's repository.
    fn read_git(include: &GitInclude, checkout: &Path) -> Result<Self, Error> {
        let name = include.to_string();
        // The checkout may not have a ref for `rev`, but its HEAD always points there.
        match read_committed(|| Ok(git::git_cmd_at(checkout)?), "HEAD", &include.path) {
            Ok(config) => {
                let mut dir = checkout.join(&include.path);
                dir.pop();
                Ok(Self { name, dir, config })
            }
            Err(error) => Err(Error::Load { file: name, error }),
        }
    }
}

/// Read and parse an included file from the Git objects of `rev`.
///
/// Reading the working tree instead would follow a committed symlink, which could point
/// to any file on this machine.
pub(crate) fn read_committed(
    git: impl Fn() -> anyhow::Result<Cmd>,
    rev: &str,
    path: &Path,
) -> anyhow::Result<Config> {
    // Literal pathspecs keep a leading `:` in the path from being read as Git syntax.
    let output = git()?
        .args([
            "--literal-pathspecs",
            "ls-tree",
            "-z",
            "--full-tree",
            rev,
            "--",
        ])
        .arg(path)
        .output_sync()?;
    let entry = str::from_utf8(&output.stdout)?;
    // The format is `<mode> <type> <object>\t<path>\0`.
    let Some((info, _)) = entry.split_once('\t') else {
        anyhow::bail!("`{}` does not exist in this revision", path.display());
    };
    let object = match info.split(' ').collect::<Vec<_>>().as_slice() {
        ["100644" | "100755", "blob", object] => *object,
        _ => anyhow::bail!("`{}` is not a regular file", path.display()),
    };

    let output = git()?.args(["cat-file", "blob", object]).output_sync()?;
    let content = str::from_utf8(&output.stdout)
        .with_context(|| format!("`{}` is not valid UTF-8", path.display()))?;
    Ok(config::parse_git_include(path, content)?)
}

/// Read every included file of a project and reject hooks that several files define.
///
/// A Git include without an entry in `checkouts` is skipped, so the caller decides whether
/// to clone missing repositories first.
pub(crate) fn read_all(
    project: &Project,
    checkouts: &FxHashMap<RemoteRepoKey<'_>, PathBuf>,
) -> Result<Vec<IncludedFile>, Error> {
    let repeated = |file: String| Error::Repeated {
        file,
        config: project.config_file().user_display().to_string(),
    };
    let mut seen_local = FxHashSet::default();
    let mut seen_git = FxHashSet::default();
    let mut files = Vec::with_capacity(project.config().includes.len());

    for include in &project.config().includes {
        match include {
            Include::Local(include) => {
                let path = include.resolve(project.config_dir());
                let file = IncludedFile::read_local(&path)?;
                // Two paths can lead to the same file through a symlink.
                if !seen_local.insert(dunce::canonicalize(&path).unwrap_or(path)) {
                    return Err(repeated(file.name));
                }
                files.push(file);
            }
            Include::Git(include) => {
                let key = include.remote.key();
                if !seen_git.insert((key, &include.path)) {
                    return Err(repeated(include.to_string()));
                }
                let Some(checkout) = checkouts.get(&key) else {
                    debug!("Skipping uncached include {include}");
                    continue;
                };
                files.push(IncludedFile::read_git(include, checkout)?);
            }
        }
    }

    // Projects of one workspace often include the same file. Report its issues once.
    for file in &files {
        for warning in file.config.warnings(&file.name) {
            warn_user_once!("{warning}");
        }
    }

    check_duplicate_hooks(project, &files)?;
    Ok(files)
}

/// Read the included files that are available without cloning. Each file is independent, so a
/// broken one does not hide the others.
pub(crate) fn read_cached(
    store: &Store,
    config: &Config,
    config_dir: &Path,
) -> impl Iterator<Item = Result<IncludedFile, Error>> {
    config.includes.iter().filter_map(move |include| {
        let include = match include {
            Include::Local(include) => {
                return Some(IncludedFile::read_local(&include.resolve(config_dir)));
            }
            Include::Git(include) => include,
        };
        let key = include.remote.key();
        match store.cached_repo(key.source(), key.rev()) {
            Ok(Some(checkout)) => Some(IncludedFile::read_git(include, &checkout)),
            Ok(None) => None,
            Err(err) => Some(Err(err.into())),
        }
    })
}

/// A hook may repeat within one file, because existing configs do that. Across files, a
/// repeated ID or alias would make `prek run <hook>` and `SKIP` ambiguous.
fn check_duplicate_hooks(project: &Project, files: &[IncludedFile]) -> Result<(), Error> {
    let project_file = format!("`{}`", project.config_file().user_display());
    let sources = files
        .iter()
        .map(|file| (file.name.as_str(), &file.config))
        .chain([(project_file.as_str(), project.config())]);

    // The files that define each ID or alias, and the names in the order they appear.
    let mut definitions: FxHashMap<&str, Vec<&str>> = FxHashMap::default();
    let mut names = Vec::new();
    for (file, config) in sources {
        for hook in config.repos.iter().flat_map(Repo::hooks) {
            let alias = hook.options.alias.as_deref();
            for name in [Some(hook.id), alias].into_iter().flatten() {
                if name.is_empty() {
                    continue;
                }
                let files = definitions.entry(name).or_default();
                if files.is_empty() {
                    names.push(name);
                }
                if files.last() != Some(&file) {
                    files.push(file);
                }
            }
        }
    }

    for name in names {
        let files = &definitions[name];
        if files.len() > 1 {
            return Err(Error::DuplicateHook {
                hook: name.to_owned(),
                project: project.to_string(),
                files: files.iter().map(|file| format!("  - {file}")).join("\n"),
            });
        }
    }
    Ok(())
}

/// The paths in the repository at `root` that decide what a local include contains. They are
/// relative to `root`.
///
/// Git tracks a symlink and its target separately, and both have to be committed. A missing
/// file yields no paths, because reading the include reports it with a better error. Files
/// in a submodule or another nested repository are left out: a commit does not contain them.
pub(crate) fn committed_paths(root: &Path, include: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    // This also rules out a symlink loop, so following the links below always ends.
    let (Ok(root), Ok(_)) = (dunce::canonicalize(root), dunce::canonicalize(include)) else {
        return paths;
    };

    let mut next = include.to_path_buf();
    while let (Some(parent), Some(name)) = (next.parent(), next.file_name()) {
        // Git does not track paths below a symlinked directory, so resolve the folder first.
        let Ok(parent) = dunce::canonicalize(parent) else {
            break;
        };
        let path = parent.join(name);
        if let Ok(relative) = path.strip_prefix(&root)
            && !is_in_nested_repository(&root, relative)
        {
            paths.push(relative.to_path_buf());
        }
        match fs_err::read_link(&path) {
            Ok(target) => next = parent.join(target),
            Err(_) => break,
        }
    }
    paths
}

fn is_in_nested_repository(root: &Path, file: &Path) -> bool {
    file.ancestors()
        .skip(1)
        .take_while(|dir| !dir.as_os_str().is_empty())
        .any(|dir| root.join(dir).join(".git").exists())
}
