# Soundkeep project rules

## Version and changelog

Every completed task that changes project files gets one version bump and one
dated entry in `CHANGELOG.md`. This includes documentation, tests, refactors,
formatting, configuration and project rules. Group related edits and review
fixes for the same task under that version. Read-only work needs no bump.

1. Start from the current `[package].version` in `Cargo.toml`, including any
   uncommitted bump. Use the highest applicable Semantic Versioning increment.
   - **Major** for breaking changes. Reset minor and patch to zero.
   - **Minor** for backward-compatible features. Reset patch to zero.
   - **Patch** for fixes and all other changes, including maintenance.
2. Update `Cargo.toml` and the `soundkeep` package in `Cargo.lock` together.
   Keep `Cargo.toml` as the source of truth for desktop and web builds.
3. Follow Keep a Changelog. Insert `## [X.Y.Z] - YYYY-MM-DD` immediately below
   `## [Unreleased]`, using the actual date of the change. Keep releases newest
   first, even on the same day. Move any notes for this task into the new
   section. Preserve unrelated pending notes and previous releases.
4. Use only applicable headings in this order, each with concise bullets
   describing what changed and its impact on users or contributors.
   Use `### Added`, `### Changed`, `### Deprecated`, `### Removed`, `### Fixed`
   and `### Security`. Include upgrade steps for breaking changes.
5. Before finishing, verify that the manifest, lockfile and newest dated
   changelog heading agree and the release notes describe the completed work.
