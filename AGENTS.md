# Working on Dopamisk

Guidelines for anyone changing this repository, people and coding agents
alike (Claude, Codex, Cursor, OpenCode or any other).

## Platforms

Dopamisk targets Linux only:

- **Wayland** is the main target: KDE Plasma, Sway, Hyprland and GNOME.
  Test there first.
- **X11** is best effort: keep it working, but it gets less testing.
- **Windows isn't supported for now** (see the README). CI and releases
  don't build it. Leave the `#[cfg(windows)]` code as it is: don't spend
  time building, testing or fixing it, and don't delete it as part of
  an unrelated change.

## Commits

Every commit is a [Conventional Commit](https://www.conventionalcommits.org/):

```
type(scope): description

Body: why the change was made, wrapped at 72 columns.

Footer: trailers, and `BREAKING CHANGE: ...` when needed.
```

- **type** is one of `feat`, `fix`, `perf`, `refactor`, `docs`, `test`,
  `build`, `ci`, `style`, `chore`, `revert`.
- **scope** is optional and names the area changed, as in past commits:
  `tray`, `sync`, `hotkeys`, `previews`, `theme`, `cli`, `x11`, `wayland`...
- **description** is imperative and starts lowercase:
  `fix(tray): show the icon at 16 px`, not `Fixed the tray icon.`
- The whole first line is at most 72 characters.
- A breaking change adds `!` after the type or scope (`feat!: ...`,
  `build(cli)!: ...`) and says what breaks in the body or in a
  `BREAKING CHANGE:` footer.

This is enforced: CI checks every commit of a pull request against
`committed.toml` with [committed](https://github.com/crate-ci/committed),
and a pull request with a non-conforming commit can't be merged. To check
before pushing, run `committed origin/master..HEAD`.

Why it matters: pull requests land with a rebase merge, so each commit
reaches `master` as is, and releases are made from these messages (see
Releases below).

Keep commits atomic: each one does one thing. Split a refactor or a fix
from the feature that needs it, and make each commit build and pass the
tests on its own.

Commits written with an AI agent end with an
`Assisted-by: <agent>:<model id>` trailer (for example
`Assisted-by: Claude:claude-opus-5-5`), with the agent's exact model ID
and no provider prefix, and no `Co-Authored-By` trailer.

## Pull requests

- Never commit to `master` directly: open a pull request.
- Merge with **rebase and merge** only. Merge commits and squash merging
  are turned off.
- Merge only when CI is green, and only with the maintainer's approval.

## Releases

The maintainer releases by hand when it's worth it: "Run workflow" on
the Release workflow (`.github/workflows/release.yml`) in the Actions
tab, on `master`. Everything merged since the last release goes out
together, with no release PR and no version commit. git-cliff works out
the next version from the commit messages since the latest `v*` tag
(`cliff.toml`), taking the biggest bump among them:

- `fix` or `perf`: patch, 1.2.3 → 1.2.4
- `feat`: minor, 1.2.3 → 1.3.0
- breaking change (`!` or a `BREAKING CHANGE:` footer): major, 1.2.3 → 2.0.0
- anything else alone (`docs`, `refactor`, `ci`...): nothing to release

A breaking change means users have to change something: their config
file, a CLI command or flag, or where Dopamisk keeps its files. Don't
mark refactors or internal changes as breaking.

The release notes are built from the same messages, so write the
description for someone who uses Dopamisk.

The version lives in the git tag, not in `Cargo.toml` (kept at 0.0.0):
`build.rs` reads it from the latest tag, or from `DOPAMISK_VERSION` when
the release workflow sets it. Never create or push `v*` tags by hand.

## Before pushing

```sh
scripts/check.sh
```

It runs the checks CI runs on a pull request (commit messages, fmt,
clippy, unit tests) and prints only what fails.
A check whose tool isn't installed is skipped, with a hint on how to get
it and a warning at the end: install it and run the script again before
pushing.

The repository is public: make up every player, corporation, alliance and
channel, and look at your pictures. The script also looks for the names
in your own Dopamisk config, if you have one (characters, accounts,
channels, alert pilots, mining sources), but not for places: see
`scripts/private-names.py`.

`./run-tests.sh` also runs the integration tests, which need a display
(see the comment at the top of that script). They open real windows and
send keyboard and mouse input through uinput, so on your own desktop
they take over focus while they run: run them when you're away from the
keyboard or in a nested compositor, and never from an agent without
asking.

## EVE's game data

`assets/eve/universe.json` and `types.json`, the systems, gates and item
types, are generated from CCP's static data by `scripts/eve-data.py`. To
update them after an EVE patch, or to change what they hold, follow
`docs/eve-data.md`.

## Agents

`.claude/agents/` holds subagents for Claude Code. Other tools can read
them as plain review checklists:

- `platform-reviewer`: before a pull request that touches window
  management, input, previews, the tray, IPC, config or paths, checks
  the diff for gaps between Wayland and X11, wrong `cfg` gating, and
  IPC or config compatibility.
- `ui-reviewer`: before a pull request that changes how a Dopamisk
  window looks or behaves, checks the diff (and a screenshot of the
  window, when there is one) against the design guidelines in
  `docs/design.md`.
- `security-reviewer`: before a pull request that touches logins, tokens,
  the keyring, the login's callback server, or what's done with text from
  strangers (chat, names, copied text), checks the diff for ways to leak
  or misuse them.
- `docs-reviewer`: before a pull request that changes something a user
  can see or set, says which pages and screenshots have to change,
  whether the text is true in the code, and whether it reads well.
- `privacy-reviewer`: before every push, and always when there's a
  picture, looks for anything that tells who a contributor or a user is,
  or where they play. It opens every picture.
- `marketing`: when a feature is done, and before its page is written,
  proposes what to tell players about it: headline, two sentences, the
  picture and where it goes, or that it isn't worth a mention.

- Keep `Copyright (c) 2025 Isomerc` in `LICENSE.md`: Dopamisk is a fork of
  [Nicotine](https://github.com/isomerc/nicotine).
