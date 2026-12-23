# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project uses [Calendar Versioning](https://calver.org/) (`YYYY.MM.DD`, the UTC release date).

## [Unreleased]

### Added
- The model's context window size, first in its parentheses: `Opus 5.6 (1M, high)`. `--hide size` leaves it out. Model names that already end in the size, such as `Sonnet 4.6 (1M context)`, show it once.
- The auto-compact window after the usage percentage, when it's smaller than the model's context window: `46% of 400k`. Claude Code measures the percentage against it since 2.1.336. It's worked out from the token count and percentage, since Claude Code doesn't send it. `--hide window` leaves it out.

### Fixed
- The subscription plan is also left out on Bedrock's Mantle endpoint, Claude Platform on AWS and Claude Models on Google Cloud, which bill separately from it.

## [2026.10.28.2]

### Added
- Your Claude subscription plan, such as `Max 5x`, before the rate limits. It's read from the account details in `~/.claude.json` (or `$CLAUDE_CONFIG_DIR/.claude.json`), since Claude Code doesn't send the plan to status lines. It's left out on Bedrock, Vertex and Foundry, and `--hide plan` turns it off and skips reading the file.
- `fast` in the model's parentheses when fast mode is on: `Opus 5.5 (high, fast)`, or `Opus 5.5 (fast)` when there's no effort level.
- A `--hide` option to leave out segments, such as `--hide cost,resets`. Hiding `git` also skips the `git` call. Unknown names are ignored with a warning on stderr, and `--help` lists the segment names.

## [2026.10.28]

### Added
- The time left until each rate-limit window resets, after its percentage (`5h:23% ↻2h14m`).
- Commits ahead of and behind the branch's upstream, after the branch (`(master ↑2↓1)`).
- A `+` after the branch when changes are staged.

### Changed
- The `*` after the branch now means unstaged changes (or unresolved conflicts) only. A branch with only staged changes shows `+` instead.

### Removed
- The pull request number next to the branch. Claude Code's own footer already shows the branch's pull request, with its review state and a link.

### Fixed
- Control characters in the directory, branch, model or output style name are dropped, so they can't inject terminal escape sequences into the status line.

## [2026.10.25.2]

### Added
- The branch's open pull request number next to the branch, such as `(feat/login* #12)` (`!12` for a GitLab merge request). It's colored by review state and links to the PR in terminals that support OSC 8 hyperlinks.

### Changed
- Clippy runs on Windows, Linux and macOS in CI. The Release workflow runs only from `master` and tests the static Linux (musl) build it ships.

### Fixed
- The cost is rounded to cents on its decimal value, half away from zero, so `0.145` shows as `$0.15` and `0.125` as `$0.13` (both were rounded down before).
- A file or branch name that isn't valid UTF-8 no longer hides the git branch.
- The home folder is found even when `HOME` / `USERPROFILE` is unset, so the `~` shortening still works.
- A non-Unicode path to the binary no longer crashes it.

## [2026.10.25]

### Added
- Status line showing the model and effort level, output style, a context usage bar, session cost, Claude.ai rate limits, the working directory and the git branch with a changes marker.
- Native builds for Windows x64, Linux x64 (static musl, works in WSL), and macOS on Apple silicon and Intel.
- CI running formatting, Clippy and tests on Windows, Linux and macOS, and a manually triggered release workflow.
