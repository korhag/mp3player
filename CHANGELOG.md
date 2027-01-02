# Changelog

All notable changes to Soundkeep are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.9.0] - 2027-01-02

### Added

- Preview full-library imports and exports on the private server, or use Sync Now to merge changes in both directions. Offline edits remain pending until acknowledged.
- Review group assignments, compare conflicting notes and clip times, and confirm all proposed removals in one list. Recover metadata from a backup before a bulk change.

### Changed

- Podcast Index shows a green check only after verification. Both credential fields are masked, and desktop credentials move from settings to protected storage.
- Automatic sync applies compatible edits while holding unresolved changes for review. JSON backups and downloaded audio remain available offline.

### Fixed

- Missing records no longer imply deletion. Interrupted syncs can retry without duplicating records or discarding newer edits.

## [0.8.4] - 2026-12-30

### Fixed

- After a Lock Screen pause, Soundkeep keeps a quiet audio signal running so Play can resume without reopening the app. The previous silent loop stopped as soon as the app left the screen.
- A resume that is still moving is no longer treated as a stall, so the progress bar does not jump back to the pause point.

## [0.8.3] - 2026-12-30

### Added

- After a Lock Screen or Control Center pause, Soundkeep keeps a silent audio loop running so Play can resume without reopening the app. The loop stops after an in-app pause, at the end of the queue, or after two hours paused.

### Changed

- Background Play no longer reloads the episode when the clock stays frozen. Soundkeep still checks that playback actually advances and retries once from the pause point.

## [0.8.2] - 2026-12-30

### Changed

- The Home Screen install identity is now the name `soundkeep` instead of `/`. iOS reads that identity when you add the app, so an existing icon keeps the old identity until you add Soundkeep again. Keep the old icon until the new one works, because downloads and phone-only music stay with the icon that saved them.

### Fixed

- Safari now reads the current web app manifest instead of a pinned older copy, so a new Home Screen install can pick up the updated identity.

## [0.8.1] - 2026-12-30

### Fixed

- When background Play reports success but the episode stays frozen, Soundkeep reloads the same audio once at the pause point.
- Pausing again during recovery keeps your place, even if the browser resets the audio to zero.
- Soundkeep saves a local copy of your position when the player leaves the screen so a fresh launch can recover the last few seconds if the normal save was interrupted.

## [0.8.0] - 2026-12-30

### Added

- **Settings → Playback events** shows a live history that stays on the device across launches. Copy recent events without episode titles or addresses to help diagnose silent playback.

### Fixed

- The web player protects the pause point while checking for steady playback and retries a stalled resume once, including when a stream stops receiving data.
- Moving to the next episode no longer clears the audio source between tracks. The event history distinguishes episode endings from remote Play and Pause requests.

## [0.7.1] - 2026-12-29

### Fixed

- The iPhone mini player and tabs stay below the scrolling list, keeping the last item within reach.
- Resuming from the Lock Screen, Control Center or headphones now checks playback progress and retries a stalled episode once from the paused position.

## [0.7.0] - 2026-12-29

### Added

- Saved → Shows now keeps named lists as collapsible sections, with New list, Select → Add to list, and long-press drag and drop.
- Library → Music can copy songs from Files onto this phone, organize them in local folders, and optionally upload the originals to the private server.
- The player shows Seeking, Buffering and Loading, offers Resume or Retry after an interruption, and keeps a short playback event log on the device.

### Changed

- Opening a show displays saved episodes immediately and refreshes in the background. Rewind, scrubbing and lock-screen seeks share one path and save the settled position once.
- Phone-only tracks stay in local playlists and are not written into synced playlists.

### Fixed

- Saved shows open through the same loader as Podcasts, so cached episodes appear without waiting on a feed refresh.
- Mobile uploads skip tracks already on the server and refuse to overwrite another track’s path.
- Windows builds now record release file paths with forward slashes so update checks can verify `index.html`.
- Reading tags from a Files import no longer reloads the app, so the new songs appear immediately.

## [0.6.1] - 2026-12-28

### Added

- A desktop test checks that the newest changelog entry matches the app version, has a valid date and includes release notes.

### Changed

- Codex and Cursor now require a version bump and dated release notes for every completed change, including documentation and maintenance.

### Fixed

- The server now identifies itself to podcast hosts with the current Soundkeep release version.

## [0.6.0] - 2026-12-28

### Added

- Search Apple Podcasts on request when direct Podcast Index search is unavailable.
- Install Soundkeep from your private server on the iPhone Home Screen. Listen to downloads offline, choose any desktop theme and install releases with the update badge.
- Connect in Settings → Server to sync podcast favorites, groups, saved episodes, clips, notes, lists and listening positions. Transfer Podcast Index credentials with a one-time code.
- Upload selected music folders from Library or index existing server folders. Stream individual tracks and keep songs, playlists and podcast episodes offline.
- Sync named music playlists by track content, keeping local M3U8 files, active queues and download choices on each device.
- Capture clips and notes offline and sync them on reconnect. Download or export clip audio on request and control playback from the lock screen on supported devices.

## [0.5.0] - 2026-12-10

### Added

- Click the version in the footer to check the local project for updates or read release notes. On Windows, build an update while listening and restart into it using the same Start menu and taskbar shortcuts.

### Changed

- The podcast Show panel groups its actions beside the artwork. Long descriptions open with a three-line preview and a Show more button.

## [0.4.0] - 2026-12-07

### Added

- Drop a podcast panel on the middle of another to combine them as tabs. Click a tab to switch, or drag a tab's title bar to an edge to split it back out.

## [0.3.1] - 2026-12-07

### Changed

- Episode lists show the date, length, and progress on one line with the full episode name below it, so long names take fewer rows.

## [0.3.0] - 2026-11-30

### Added

- Browse saved music folders inside Library and see which songs are queued. Add a folder in order, shuffle whole folders, or shuffle individual songs.
- Remove a folder’s songs from the queue in one action. Refresh or forget saved folders independently of playback.

## [0.2.1] - 2026-11-30

### Changed

- Simplified first-time installation and removal on Windows, Linux, and macOS, with Soundkeep available from the application launcher.

### Fixed

- Windows setup checks for the required C++ build tools before building and can offer to install them.

## [0.2.0] - 2026-11-18

### Added

- Star podcast episodes and browse your saved shows, episodes, clips, notes, and named lists in the Saved tab.
- Mark a podcast clip while listening, add notes to clips or whole episodes, and export clips as MP3 files.
- Export, append, and import Soundkeep JSON for selected items, named lists, and the whole collection.

### Changed

- Opening a podcast refreshes its episodes from RSS and keeps cached episodes available if the refresh fails.

## [0.1.14] - 2026-11-04

### Added

- Opening Soundkeep offers to install a newer build already pulled into the project folder. Installing updates the application menu, taskbar, and shortcuts.

## [0.1.13] - 2026-10-23

### Added

- Opening the app reloads favorite shows after Podcast Index connects.

## [0.1.12] - 2026-10-22

### Added

- A refresh icon next to Show and Episodes reloads that show's episodes.

## [0.1.11] - 2026-10-21

### Changed

- The episode filter matches whole words. One typo still finds the name, and the closest titles are listed first.

## [0.1.10] - 2026-10-21

### Fixed

- Clicking a favorite leaves the list where it is. The right-click menu opens next to the pointer.
- A favorite uses a hand pointer until you are actually dragging it.
- The show that is playing has a border. The show you selected is filled in. A show that is both has the border and the fill.

## [0.1.9] - 2026-10-20

### Fixed

- Dragging a favorite keeps the list where you scrolled. Drop a show to reorder it, group it, or take it out of a group. A short click still opens the show.
- While a show is held, the bottom of the favorites list says "Drop here to remove from group."

## [0.1.8] - 2026-10-20

### Fixed

- Dropping a favorite onto another show in the same group moves it to that show. A label with the show name follows the pointer while you hold it.

## [0.1.7] - 2026-10-20

### Fixed

- Click or double-click a favorite show to open it. Hold a show and drop it on the top or bottom of a row to reorder, or on the middle of another show to group them.

## [0.1.6] - 2026-10-20

### Added

- The app reopens on the last tab, and on the podcast that was open when it closed.
- Header logo with the Soundkeep name, recolored so it stays readable on the current theme.

### Changed

- Renamed the app from MP3Player to Soundkeep, including the binary, installers, and data folder. An existing library moves to the new folder on first launch.
- Enlarged the play and pause button and placed it on a faint chip.

### Fixed

- Holding a favorite and dropping it on another show groups them. Dropping it on the line between rows reorders it. A short click still opens the show.
- Dragging a favorite show or group keeps its drop target when the list redraws.
- Reinstalling Soundkeep closes a running copy first, so the new program file can replace the old one.
- Windows title bar and taskbar show the app icon.
