use std::ops::Range;
use std::path::Path;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer};
use serde_saphyr::Spanned;

use crate::config::parse_project_toml;
use crate::fs::Simplified;
use crate::yaml::serialize_yaml_scalar;

use super::{FrozenCommentSite, FrozenRef, Revision};

static FROZEN_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"#\s*frozen:\s*([^\s#]+)").expect("frozen ref regex must be valid")
});

static YAML_REV_LINE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s+rev:\s*['"]?[^\s#]+.*$"#).expect("YAML rev line regex must be valid")
});

static YAML_REV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^(\s+)rev:(\s*)(['"]?)([^\s#]+)(.*?)(\r?\n)?$"#)
        .expect("YAML rev regex must be valid")
});

/// The `repo` and `rev` of one entry in `repos` or `includes`.
#[derive(Default, Deserialize)]
struct YamlRevisionEntry {
    repo: Option<String>,
    rev: Option<Spanned<String>>,
}

impl YamlRevisionEntry {
    fn is_remote(&self) -> bool {
        self.repo
            .as_deref()
            .is_some_and(|repo| !matches!(repo, "local" | "meta" | "builtin"))
    }
}

/// An entry of `includes`, which is a plain path or a mapping. An untagged enum would lose
/// the source locations.
struct YamlInclude(YamlRevisionEntry);

impl<'de> Deserialize<'de> for YamlInclude {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct IncludeVisitor;

        impl<'de> Visitor<'de> for IncludeVisitor {
            type Value = YamlInclude;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a path or a mapping")
            }

            fn visit_str<E>(self, _path: &str) -> Result<Self::Value, E> {
                Ok(YamlInclude(YamlRevisionEntry::default()))
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                YamlRevisionEntry::deserialize(MapAccessDeserializer::new(map)).map(YamlInclude)
            }
        }

        deserializer.deserialize_any(IncludeVisitor)
    }
}

/// Find the line of each `rev` by its entry, or return `None` for a config without Git
/// includes. Lines are zero-based, in the order of `includes` and then `repos`.
///
/// Without Git includes, all `rev` lines belong to `repos`, and counting them is enough. It
/// also finds a `rev` that entries inherit through a merge key. With Git includes, a count
/// cannot tell which section an inherited `rev` belongs to, so every entry needs its own.
fn yaml_revision_lines(path: &Path, content: &str) -> Result<Option<Vec<usize>>> {
    #[derive(Deserialize)]
    struct Includes {
        #[serde(default)]
        includes: Vec<YamlInclude>,
    }
    #[derive(Deserialize)]
    struct Repos {
        #[serde(default)]
        repos: Vec<YamlRevisionEntry>,
    }

    let parse_context = || format!("Failed to parse `{}`", path.user_display());
    let Includes { includes } = serde_saphyr::from_str(content).with_context(parse_context)?;
    if !includes.iter().any(|include| include.0.is_remote()) {
        return Ok(None);
    }
    let Repos { repos } = serde_saphyr::from_str(content).with_context(parse_context)?;

    let lines = content.split_inclusive('\n').collect::<Vec<_>>();
    includes
        .into_iter()
        .map(|include| include.0)
        .chain(repos)
        .filter(YamlRevisionEntry::is_remote)
        .map(|entry| {
            entry
                .rev
                .as_ref()
                .and_then(|rev| own_revision_line(rev, &lines))
                .with_context(|| {
                    format!(
                        "Cannot find the `rev` of `{}` in `{}`. In a configuration with Git includes, write each `rev` on its own line of the entry it belongs to, without anchors, aliases, or merge keys",
                        entry.repo.unwrap_or_default(),
                        path.user_display()
                    )
                })
        })
        .collect::<Result<_>>()
        .map(Some)
}

/// Return the line of a `rev` that can be replaced without affecting anything else.
fn own_revision_line(rev: &Spanned<String>, lines: &[&str]) -> Option<usize> {
    // The locations differ if the value comes from an alias or a merge key.
    if rev.referenced != rev.defined {
        return None;
    }
    let index = usize::try_from(rev.defined.line()).ok()?.checked_sub(1)?;
    let caps = YAML_REV_RE.captures(lines.get(index)?)?;
    // Anything besides the value and a comment, such as an anchor or the comma of a flow
    // mapping, would be lost when the line is rewritten.
    let value = caps[4].strip_suffix(&caps[3])?;
    let rest = caps[5].trim_start();
    if value == rev.value && (rest.is_empty() || rest.starts_with('#')) {
        Some(index)
    } else {
        None
    }
}

fn parse_frozen_ref(line: &str, line_number: usize, comment_start: usize) -> FrozenRef {
    let Some(captures) = FROZEN_REF_RE.captures_at(line, comment_start) else {
        return FrozenRef {
            line_number,
            current_frozen: None,
            site: None,
        };
    };
    let frozen_match = captures.get(1).expect("capture group 1 must exist");
    FrozenRef {
        line_number,
        current_frozen: Some(frozen_match.as_str().to_string()),
        site: Some(FrozenCommentSite {
            line_number,
            source_line: line.to_string(),
            span: frozen_match.start()..frozen_match.end(),
        }),
    }
}

pub(super) fn read_frozen_refs(path: &Path) -> Result<Vec<FrozenRef>> {
    let content = fs_err::read_to_string(path)?;

    match path.extension() {
        Some(ext) if ext.eq_ignore_ascii_case("toml") => {
            let rev_spans = toml_revision_spans(path, &content)?;
            let line_starts = std::iter::once(0)
                .chain(content.match_indices('\n').map(|(pos, _)| pos + 1))
                .collect::<Vec<_>>();
            Ok(rev_spans
                .into_iter()
                .map(|span| {
                    let line_number = line_starts.partition_point(|&start| start <= span.end);
                    let start = line_starts[line_number - 1];
                    let end = line_starts
                        .get(line_number)
                        .copied()
                        .unwrap_or(content.len());
                    let line = content[start..end].trim_end_matches(['\r', '\n']);
                    let value_end = span.end - start;
                    let comment_start = if line[value_end..].trim_start().starts_with('#') {
                        value_end
                    } else {
                        line.len()
                    };
                    parse_frozen_ref(line, line_number, comment_start)
                })
                .collect())
        }
        _ => {
            let lines = content.lines().collect::<Vec<_>>();
            let rev_lines = match yaml_revision_lines(path, &content)? {
                Some(rev_lines) => rev_lines,
                None => (0..lines.len())
                    .filter(|&index| YAML_REV_LINE_RE.is_match(lines[index]))
                    .collect(),
            };
            Ok(rev_lines
                .into_iter()
                .map(|index| parse_frozen_ref(lines[index], index + 1, 0))
                .collect())
        }
    }
}

fn inline_comment_spacing(comment: &str) -> Option<&str> {
    let (spacing, _) = comment.split_once('#')?;
    spacing.chars().all(char::is_whitespace).then_some(spacing)
}

/// Rewrites one config file with the resolved revisions for its Git includes and remote repos.
pub(super) async fn write_new_config(path: &Path, revisions: &[Option<Revision>]) -> Result<()> {
    let content = fs_err::tokio::read_to_string(path).await?;
    let new_content = match path.extension() {
        Some(ext) if ext.eq_ignore_ascii_case("toml") => {
            render_updated_toml_config(path, &content, revisions)?
        }
        _ => render_updated_yaml_config(path, &content, revisions)?,
    };

    fs_err::tokio::write(path, new_content)
        .await
        .with_context(|| {
            format!(
                "Failed to write updated config file `{}`",
                path.user_display()
            )
        })?;

    Ok(())
}

/// Find each `rev` in the order of `includes` and then `repos`. In the file, the two sections
/// can appear the other way around.
fn toml_revision_spans(path: &Path, content: &str) -> Result<Vec<Range<usize>>> {
    let config = parse_project_toml(path, content)?;
    let entries = |key| {
        config
            .get_ref()
            .get(key)
            .and_then(|v| v.get_ref().as_array())
    };
    let includes = entries("includes");
    let repos = entries("repos");
    if includes.is_none() && repos.is_none() {
        anyhow::bail!("Missing `repos` array in `{}`", path.user_display());
    }
    let git_includes = includes
        .into_iter()
        .flatten()
        .filter(|include| include.get_ref().get("repo").is_some());
    let mut rev_spans = Vec::new();
    for repo in git_includes.chain(repos.into_iter().flatten()) {
        let repo = repo.get_ref();
        let name = repo.get("repo").and_then(|v| v.get_ref().as_str());
        if matches!(name, Some("local" | "meta" | "builtin")) {
            continue;
        }
        let rev = repo.get("rev").with_context(|| {
            format!(
                "Found remote repo without `rev` in `{}`",
                path.user_display()
            )
        })?;
        rev_spans.push(rev.span());
    }
    Ok(rev_spans)
}

/// Replace just the revision values and their frozen comments. Re-serializing a shared
/// manifest could change the formatting or ordering of another tool's settings.
pub(super) fn render_updated_toml_config(
    path: &Path,
    content: &str,
    revisions: &[Option<Revision>],
) -> Result<String> {
    let rev_spans = toml_revision_spans(path, content)?;
    if rev_spans.len() != revisions.len() {
        anyhow::bail!(
            "Found {} remote repos in `{}` but expected {}, file content may have changed",
            rev_spans.len(),
            path.user_display(),
            revisions.len()
        );
    }

    let mut output = String::with_capacity(content.len());
    let mut last_end = 0;
    let mut replacements = rev_spans.into_iter().zip(revisions).collect::<Vec<_>>();
    replacements.sort_unstable_by_key(|(span, _)| span.start);
    for (span, revision) in replacements {
        let Some(revision) = revision else {
            continue;
        };

        output.push_str(&content[last_end..span.start]);
        output.push_str(&toml_edit::Value::from(revision.rev.as_str()).to_string());
        last_end = span.end;
        let suffix = content[span.end..].lines().next().unwrap_or_default();
        let after_rev = suffix.trim_start();
        if let Some(frozen) = &revision.frozen {
            if !after_rev.is_empty() && !after_rev.starts_with('#') {
                anyhow::bail!(
                    "Put `rev` on its own line in `{}` to add a frozen comment",
                    path.user_display()
                );
            }
            output.push_str(inline_comment_spacing(suffix).unwrap_or("  "));
            output.push_str("# frozen: ");
            output.push_str(frozen);
            last_end += suffix.len();
        } else if after_rev.starts_with("# frozen:") {
            last_end += suffix.len();
        }
    }
    output.push_str(&content[last_end..]);
    Ok(output)
}

/// Updates `rev` values and `# frozen:` comments in a YAML config while preserving line layout.
pub(super) fn render_updated_yaml_config(
    path: &Path,
    content: &str,
    revisions: &[Option<Revision>],
) -> Result<String> {
    let mut lines = content
        .split_inclusive('\n')
        .map(ToString::to_string)
        .collect::<Vec<_>>();

    let rev_lines = match yaml_revision_lines(path, content)? {
        Some(rev_lines) => rev_lines,
        None => (0..lines.len())
            .filter(|&index| YAML_REV_RE.is_match(&lines[index]))
            .collect(),
    };

    if rev_lines.len() != revisions.len() {
        anyhow::bail!(
            "Found {} `rev:` lines in `{}` but expected {}, file content may have changed",
            rev_lines.len(),
            path.user_display(),
            revisions.len()
        );
    }

    for (line_no, revision) in rev_lines.iter().zip(revisions) {
        let Some(revision) = revision else {
            continue;
        };

        let caps = YAML_REV_RE
            .captures(&lines[*line_no])
            .context("Failed to capture rev line")?;

        let new_rev = serialize_yaml_scalar(&revision.rev, &caps[3])?;

        let comment = if let Some(frozen) = &revision.frozen {
            format!(
                "{}# frozen: {frozen}",
                inline_comment_spacing(&caps[5]).unwrap_or("  ")
            )
        } else if caps[5].trim_start().starts_with("# frozen:") {
            String::new()
        } else {
            caps[5].to_string()
        };

        lines[*line_no] = format!(
            "{}rev:{}{}{}{}",
            &caps[1],
            &caps[2],
            new_rev,
            comment,
            caps.get(6).map_or("", |newline| newline.as_str())
        );
    }

    Ok(lines.join(""))
}

#[cfg(test)]
mod tests {
    use super::{render_updated_toml_config, render_updated_yaml_config};
    use crate::cli::update::Revision;
    use std::path::Path;

    #[test]
    fn test_render_updated_yaml_config_uses_default_spacing_for_new_frozen_comment() {
        let config = indoc::indoc! {r"
            repos:
              - repo: https://example.com/repo
                rev: v1.0.0
                hooks:
                  - id: test-hook
        "};

        let rendered = render_updated_yaml_config(
            Path::new(".pre-commit-config.yaml"),
            config,
            &[Some(Revision {
                rev: "abc123".to_string(),
                frozen: Some("v1.1.0".to_string()),
            })],
        )
        .unwrap();

        assert!(rendered.contains("rev: abc123  # frozen: v1.1.0\n"));
    }

    #[test]
    fn test_render_updated_yaml_config_preserves_existing_frozen_comment_spacing() {
        let config = indoc::indoc! {r"
            repos:
              - repo: https://example.com/repo
                rev: v1.0.0   # frozen: v1.0.0
                hooks:
                  - id: test-hook
        "};

        let rendered = render_updated_yaml_config(
            Path::new(".pre-commit-config.yaml"),
            config,
            &[Some(Revision {
                rev: "abc123".to_string(),
                frozen: Some("v1.1.0".to_string()),
            })],
        )
        .unwrap();

        assert!(rendered.contains("rev: abc123   # frozen: v1.1.0\n"));
    }

    #[test]
    fn test_render_updated_toml_config_preserves_existing_frozen_comment_spacing() {
        let config = indoc::indoc! {r#"
            [[repos]]
            repo = "https://example.com/repo"
            rev = "v1.0.0" # frozen: v1.0.0
            hooks = [{ id = "test-hook" }]
        "#};

        let rendered = render_updated_toml_config(
            Path::new("prek.toml"),
            config,
            &[Some(Revision {
                rev: "abc123".to_string(),
                frozen: Some("v1.1.0".to_string()),
            })],
        )
        .unwrap();

        assert!(rendered.contains(r#"rev = "abc123" # frozen: v1.1.0"#));
    }
}
