# HTTPS includes

This proposal adds a third source to [configuration includes](config-includes.md):
a file fetched from an HTTPS URL.

```yaml
includes:
  - https://example.com/org/prek/base.yaml
  - url: https://example.com/org/prek/v3/security.yaml
    sha256: 3a6eb0790f39ac87c94f3856b2dd2c5d110e6811602261a9a923d3bb23adc8b7
```

It builds on local and Git includes and should come after them. The included
file format, hook order, and duplicate rules are the same and are not repeated
here.

## Motivation

Git includes cover most sharing between repositories, including private ones.
HTTPS adds two things:

- **Changes spread without a commit.** An unpinned URL can be updated once and
  every project picks it up. With Git includes, every project has to bump a
  `rev`.
- **No Git repository is needed.** Any web server or artifact store will do.

The first point is also the main risk. The hooks that a project runs can change
without any change in that project, and a mistake reaches everyone at once.

## Choosing between Git and HTTPS

|  | Git include | HTTPS, no `sha256` | HTTPS with `sha256` |
| -- | -- | -- | -- |
| Changes when | `rev` is changed | the server's file changes | `sha256` is changed |
| Reaches every project | after a commit in each | within about an hour | after a commit in each |
| Private sources | yes, with Git credentials | no | no |
| Works on a machine that has never fetched it | if the repository is reachable | if the server is reachable | if the server still has that exact content |
| Updated by `prek update` | yes | not needed | no |

Prefer a Git include unless you want changes to spread automatically.

## Configuration

An entry is a URL string, or a table with `url` and an optional `sha256`.

- URLs must use `https`. Plain `http` is only allowed for `localhost` and
  loopback addresses, for development and tests.
- URLs with a user name, password, or `#fragment` are errors.
- Query strings are allowed, but messages and cache metadata show them as `?…`,
  because they can contain tokens.
- `sha256` is the digest of the file's exact bytes, as printed by `sha256sum`.
- A URL whose path ends in `.toml` is read as TOML. All others are read as YAML.
- `{config_dir}` is an error in a file fetched over HTTPS, because only that one file
  is downloaded. Use a Git include to ship scripts or rule files with it.

## Without `sha256`

`prek` keeps a copy of the file and uses it for one hour without contacting the
server. `PREK_INCLUDE_CACHE_TTL` changes that time in seconds, and `--refresh`
checks immediately.

After that, the next run asks the server for a newer version:

| Server response | A copy is cached | No copy is cached |
| -- | -- | -- |
| Unchanged | Use the copy | Not applicable |
| New, valid content | Use it and warn that it changed | Use it |
| Invalid content | Use the copy and warn | Error |
| Unreachable, timed out, or an HTTP error | Use the copy and warn | Error |

Using the cached copy means that a server outage or a typo in the shared file
does not stop people from committing. A refresh may take at most 5 seconds, and
after a failure `prek` waits 5 minutes, or the cache time if that is shorter,
before it tries again. A first download may take 30 seconds.

A file that needs a newer `prek` through `minimum_prek_version` counts as
invalid content. Machines with a copy keep working and are told to upgrade.

### What this means for CI

Unless a job restores the `prek` cache from an earlier run, it has no cached copy
and always falls in the last column:

- An outage of the server fails every CI job that uses the include.
- The job runs whatever the server returns. There is no earlier copy to compare
  with, so there is no warning that the content changed.

## With `sha256`

`prek` only uses content that matches the digest. A cached copy is used without
contacting the server, even with `--refresh`.

| Situation | Result |
| -- | -- |
| Matching copy is cached and valid | Use it |
| Not cached, server returns matching, valid content | Use it |
| Not cached, server returns different content | Error |
| Not cached, server is unreachable | Error |
| Content matches but is not a valid included file | Error |

**A pinned URL should never change its content.** If it does, developers with a
cached copy see no problem, while CI and new machines fail. Publish each version
at its own URL, such as `/v3/security.yaml`, and change `url` and `sha256`
together.

The error shows both digests in full so the new one can be copied:

```text
error: SHA256 checksum mismatch for `https://example.com/org/prek/v3/security.yaml`: expected 3a6eb0790f39ac87c94f3856b2dd2c5d110e6811602261a9a923d3bb23adc8b7, got 9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08
hint: The file at this URL changed. Review the new content before you update `sha256`.
```

## Duplicate hooks after an upstream change

A shared file can gain a hook that some projects already define. The content is
valid, so it is accepted, and the duplicate check then fails in those projects.
None of them changed anything.

This is why HTTPS includes should wait until a project can leave out an included
hook, which the
[main proposal](config-includes.md#decisions-to-confirm) leaves for later. The
affected project can then fix the problem in its own config. The error should
also mention that the include changed recently, so people know where to look.

## Commands

| Command | With HTTPS includes |
| -- | -- |
| `prek run`, `list`, `exec`, `prepare-hooks` | Fetch when needed. |
| `prek validate-config` | Skips files that are not cached, with a warning. Fetches them with `--full`. |
| `prek update` | Leaves `url` and `sha256` unchanged. |
| `prek cache gc` | Removes cached files that no tracked config uses. Never fetches. |
| Shell completion | Uses cached files only. Never fetches. |

A URL is fetched at most once per command, even if several projects include it.

## Security

Whoever controls an unpinned URL can run code on every machine that uses it,
including CI jobs with access to secrets, and can change that code at any time.
`docs/security.md` will recommend a pinned include or a Git include at a full
commit SHA wherever secrets are available.

A redirect may go to another host, but never from `https` to `http`. Files larger
than 1 MiB are rejected. Proxy and certificate settings work as they do for other
downloads.

## Alternatives considered

- **Blocking redirects to private network addresses.** This would need address
  checks in the DNS resolver, exceptions for proxies, and an opt-in for company
  servers. For an unpinned include it protects little, since whoever controls the
  URL can already run code on the machine. For a pinned include, a malicious
  server could make `prek` send a request to an internal address, but it would
  not see the response. That does not justify the complexity.
- **Updating `sha256` with `prek update`.** At a URL that never changes there is
  nothing to update. At a URL that does change, the pin breaks CI before anyone
  runs the update. Git includes already offer reviewed updates that work.
- **Asking before running changed content.** CI cannot answer, and developers
  would learn to accept every prompt.
- **Failing when the server is unreachable.** This would make every outage block
  commits.

## Open questions

1. **Is automatic propagation worth its risks?** If not, Git includes are enough
   and this proposal can be dropped. *Recommendation:* ship local and Git
   includes, then decide based on what users ask for.
2. **Should `sha256` be required?** That would remove the risks of unpinned
   includes, along with the main advantage over Git. *Recommendation:* keep it
   optional, and consider a setting that lets an organization require it.
3. **Is one hour the right default?** A longer time means fewer requests, and a
   shorter one spreads changes faster. *Recommendation:* one hour, which matches
   the workspace cache.

## Implementation notes

- **Cache layout.** Content is stored under its digest, with a separate small
  metadata file per URL holding the fetch time, `ETag`, and last failure. Pinned
  includes look up the digest directly.
- **Writing.** Content is validated before it is cached, and files are written
  through a temporary file and a rename, so parallel runs are safe.
- **Reading.** Content is hashed again on every read. A damaged copy counts as
  missing, and no `ETag` is sent for it, because an "unchanged" answer would be
  useless.
- **Several `prek` versions.** A cached copy may have been accepted by a version
  with different rules. If an unpinned copy no longer validates, it also counts as
  missing.
- **Failed refreshes.** The fetch time stays as it was, so the copy remains
  expired. The failure time is recorded separately to delay the next attempt.
- **Timeouts.** The limits cover the whole operation, including DNS and
  redirects. The shared HTTP client only limits connecting and inactivity.
- **Cache key in CI.** `prek cache config-hash` cannot see that the content of an
  unpinned URL changed. CI then restores an older cache and rebuilds the missing
  environments on every run, which is slower but still correct.
- **Garbage collection.** Cached files are not linked to the config that needed
  them. If any tracked config cannot be read, `prek cache gc` keeps all cached
  includes.
