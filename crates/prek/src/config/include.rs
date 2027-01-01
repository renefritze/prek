use std::fmt::{Display, Formatter};
use std::path::{Component, Path, PathBuf};

use serde::de::{Error as DeError, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};

use super::repo::RemoteRepo;
use crate::fs::{PathClean, expand_tilde, normalize_path};

/// One entry of `includes`: a file whose hooks run before the project's own.
#[derive(Debug, Clone)]
pub(crate) enum Include {
    Local(LocalInclude),
    Git(GitInclude),
}

#[derive(Debug, Clone)]
pub(crate) struct LocalInclude {
    /// The path as written in the configuration.
    path: PathBuf,
}

impl LocalInclude {
    /// Resolve the path from the folder of the config file that lists this include.
    pub(crate) fn resolve(&self, config_dir: &Path) -> PathBuf {
        config_dir.join(expand_tilde(self.path.clone())).clean()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct GitInclude {
    /// A hook repository without hooks, so that includes share its cache and update logic.
    pub(crate) remote: RemoteRepo,
    /// A normalized path that cannot leave the repository.
    pub(crate) path: PathBuf,
}

impl Display for GitInclude {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "`{}` in `{}` at `{}`",
            self.path.display(),
            self.remote.repo(),
            self.remote.rev
        )
    }
}

fn local_include<E: DeError>(path: &str) -> Result<Include, E> {
    if path.is_empty() {
        return Err(E::custom("the path of an include cannot be empty"));
    }
    if path.contains("://") {
        return Err(E::custom(format!(
            "`{path}` is a URL, not a local path. To include a file from a Git repository, set `repo`, `rev`, and `path`"
        )));
    }
    Ok(Include::Local(LocalInclude {
        path: PathBuf::from(path),
    }))
}

fn git_include<E: DeError>(repo: String, rev: String, path: &str) -> Result<Include, E> {
    if matches!(repo.as_str(), "local" | "meta" | "builtin") {
        return Err(E::custom(format!(
            "`{repo}` is not a Git repository. Leave out `repo` to include a local file"
        )));
    }

    let path = normalize_path(Path::new(path).clean());
    let stays_inside = path
        .components()
        .all(|component| matches!(component, Component::Normal(_)));
    if path.as_os_str().is_empty() || !stays_inside {
        return Err(E::custom(
            "`path` must name a file inside the repository, relative to its root",
        ));
    }
    Ok(Include::Git(GitInclude {
        remote: RemoteRepo::without_hooks(repo, rev),
        path,
    }))
}

impl<'de> Deserialize<'de> for Include {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct IncludeVisitor;

        impl<'de> Visitor<'de> for IncludeVisitor {
            type Value = Include;

            fn expecting(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
                f.write_str("a path, or a mapping with `repo`, `rev`, and `path`")
            }

            fn visit_str<E: DeError>(self, path: &str) -> Result<Self::Value, E> {
                local_include(path)
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut repo: Option<String> = None;
                let mut rev: Option<String> = None;
                let mut path: Option<String> = None;

                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "repo" => repo = Some(map.next_value()?),
                        "rev" => rev = Some(map.next_value()?),
                        "path" => path = Some(map.next_value()?),
                        // Ignoring a typo could silently include a different file.
                        _ => return Err(M::Error::unknown_field(&key, &["repo", "rev", "path"])),
                    }
                }

                let path = path.ok_or_else(|| M::Error::missing_field("path"))?;
                match (repo, rev) {
                    (Some(repo), Some(rev)) => git_include(repo, rev, &path),
                    (Some(_), None) => Err(M::Error::missing_field("rev")),
                    (None, Some(_)) => Err(M::Error::missing_field("repo")),
                    (None, None) => local_include(&path),
                }
            }
        }

        deserializer.deserialize_any(IncludeVisitor)
    }
}
