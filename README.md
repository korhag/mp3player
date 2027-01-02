# Soundkeep

Soundkeep is a music and podcast player for [desktop](#desktop-installation) and the [iPhone Home Screen](#iphone-home-screen).

## iPhone Home Screen

1. Connect the iPhone to Tailscale using the same account as the private Soundkeep server. Open the server's HTTPS link in Safari on iOS 17 or later.
2. Tap **Share → Add to Home Screen**, enable **Open as Web App** if offered, then tap **Add**. Launch Soundkeep **from its new icon** while connected. Tap the version at the top and wait for **Ready offline**. Safari and the installed app can have separate storage.
3. If an older Soundkeep icon is already on the Home Screen, keep it until the new install works. Open the server link in Safari, reload twice, and confirm `/manifest.webmanifest` contains `"id": "soundkeep"`. Add Soundkeep to the Home Screen again and open that new icon. Downloads and phone-only music stay with the icon that saved them, so copy or re-download anything you still need before you delete the old icon.
4. On the updated desktop app, enter the same link in **Settings → Server** and choose **Connect**. This view also shows a QR code and **Copy link**. Choose **Share Podcast Index credentials** if your desktop already has them.
5. In the installed app open **Settings → Podcast Index**. Enter the eight-digit code within five minutes or enter your key and secret directly. The code works once. A green **✓ Connected** means Podcast Index accepted the current credentials. This check works independently of server sync. Retry a failed check after reconnecting. **Forget credentials** clears the saved pair from this device.

Desktop stores the pair in the operating system’s credential store. Unlock it when upgrading so Soundkeep can verify the migration before removing the old settings fields. On Linux, use an unlocked Secret Service keyring. A complete pair of Podcast Index environment variables still takes precedence. The PWA keeps encrypted credentials on each device. The optional pairing code uses a temporary handoff on the private server. Metadata sync, backups and JSON files exclude the credentials.

### Review and sync podcasts

Open **Settings → Server** on desktop or tap the server badge on iPhone or iPad. Review the first connection, then use **Sync Now** for an incremental merge. The summary shows additions, updates, removals and conflicts. Automatic sync applies safe changes while Soundkeep is open and checks again after reconnecting or returning to the app.

- **Export to Server** merges the whole podcast library into the server. **Import from Server** merges it into this device. Each action preserves unrelated records. If automatic sync is on, two-way sync resumes immediately afterward and can transfer other edits in the opposite direction. Pause it first to keep the transfer one-way.
- Choose the local or server group for each show. Apply the same choice to the remaining group conflicts in this review if needed. Different versions of notes and clips default to **Keep both**.
- Review all proposed removals together. One confirmation covers the listed records. Postponing keeps them pending while unrelated edits continue. Missing items alone never authorize removal.
- Local JSON remains available for selective transfers. To undo a bulk change, open the server settings and restore a metadata backup. Restoring pauses automatic sync. Review **Sync Now** before turning it back on. Audio stays on the device.

### Listening and syncing

- Tap a download arrow to save audio. Folder and playlist menus can download several tracks at once. Keep the app open during large transfers. Open **Library → Downloads** to retry interrupted transfers or remove copies. The browser can reclaim space under storage pressure.
- Open **Library → Music → Add from Files** to copy songs from the iPhone into Soundkeep. Choose several files, confirm one destination folder, and wait for the copy to finish. Soundkeep cannot delete the originals. Keep a backup, then remove files in Files only after you confirm they play offline. Use **Select → Upload to server** when you want a private-server copy. Uploads never start just because the phone reconnects.
- Open **Saved → Shows** to create lists, collapse them, and drop a show onto a list or onto another show. **Select → Add to list** does the same without dragging.
- With internet but no Tailscale, Soundkeep tries Podcast Index and public RSS feeds directly. Some hosts block browser requests. For another way to discover shows, tap **Search Apple Podcasts** in the search results. This sends the query to [Apple’s directory](https://performance-partners.apple.com/search-api) without your Podcast Index credentials. If a host blocks downloads, reconnect to the private server for the fallback or import an audio file. With no internet, browse cached shows and play downloaded audio.
- Tap the mini player for the full controls. Start playback before locking the phone. If playback stops, open Soundkeep from its Home Screen icon and tap **Play** or **Resume playback**. iOS controls whether a background app receives the Play request and which app opens when you tap an episode title.
- In **Soundkeep → Settings → Playback events**, use **Copy events** to copy the most recent 60 events. The list stays on this device across launches and excludes episode names, addresses and credentials. Times marked `hidden` refer to events while Soundkeep was in the background.
- Tap **Clip** and **End clip** to save a range. Sync sends the range and notes. Tap download on a clip to render an MP3, or play it from a downloaded parent episode.
- The badge distinguishes a connected server, an unreachable server and an offline device. Tap it for the last successful sync, pending changes and a manual check. Favorites, groups, saved items, notes, clips, lists, episode progress and named music playlists sync on reconnect. Downloads, active queues, mixed playlists and settings stay on each device.
- Use **Library → Folders → Upload to server** on desktop or add files to the indexed folders below. Desktop music playlists sync once all tracks can be matched by content. Synced playlists appear separately on desktop and leave the original M3U8 files intact.
- For a new release, tap **Update available** and confirm the install. Soundkeep verifies the files before reopening and keeps the previous version for rollback. The version button shows the build and restore option.

### Hosting on a private Linux server

Use a trusted, single-user server with Node.js 24 or newer, npm, Git, systemd user services and a signed-in Tailscale user with HTTPS enabled. From the checkout, run the installer as the account that owns it.

```sh
bash server/install-host.sh
```

The installer sets up a loopback service on port 8788 and Tailscale Serve on HTTPS port 8443. If Tailscale denies the route, run the following command in an administrator terminal on that server.

```sh
sudo tailscale serve --bg --https=8443 http://127.0.0.1:8788
```

Use the private `https://<server>.<tailnet>.ts.net:8443/` address printed by `tailscale serve status`. Keep the backend on loopback. It relies on Tailscale Serve for the owner's login header. Devices signed in as another user or tagged devices will be refused. Leave Funnel off.

The service indexes `~/Music/Soundkeep` in place. To change folders, set `SOUNDKEEP_MUSIC_ROOTS=/path/to/music:/another/folder` in `~/.config/soundkeep/server.env` and run `systemctl --user restart soundkeep.service`. Subfolders are scanned every minute and symlinks are skipped. Back up the database and uploaded music under `~/.local/share/soundkeep-server` along with the original indexed folders.

**Upgrading to 0.9.0.** Update the private server and clients together. Earlier servers cannot preview edits. After the first reviewed write the updated server refuses writes from older clients. Keep their local data and update them in place so pending edits can still be reviewed.

**Server recovery.** The database retains five recent metadata snapshots before bulk or destructive writes. For recovery, stop the user service and run `node server/recover.mjs list` as the server owner with the same `SOUNDKEEP_DATA` as the service. Run `node server/recover.mjs restore BACKUP_ID` with the selected number. This saves the current state first, restores earlier versions of the listed podcast records and preserves unrelated later additions. Restart the service, then reconnect desktop and use **Sync Now** on mobile to review the restored library.

On this checkout the installer enables a local post-merge hook. A fast-forward pull on `main` builds and tests a staged release, switches the user service and checks its health. Run `bash server/publish.sh` manually after other update methods. Use `journalctl --user -u soundkeep.service` to diagnose startup issues. Enable systemd lingering for the service account if it needs to run while logged out.

To test a development checkout, use `npm ci`, `npm run build` and `npm test`. The mobile integration suite uses temporary data and silent audio. Install the matching Playwright browsers with `npx playwright-core install chromium webkit` and run `npm run test:browser` and `BROWSER=webkit npm run test:browser`. Test Home Screen installation and locked-screen playback on a physical iPhone.

### Installed iPhone checks

Browser tests cannot prove iOS background audio. On the installed Home Screen app:

1. Note the iOS version and the version at the top of Soundkeep. If the iPhone is on iOS 26.0 or 26.0.1, update iOS first. Those releases have audio bugs in Home Screen apps. Play a streamed episode and lock the phone. Pause from the Lock Screen, wait 5 seconds, and press Play. Repeat after 30 seconds, 10 minutes, and 30 minutes. Also pause mid-sentence and press Play once after two seconds. Listen for the next words while the phone stays locked. Repeat after 15–30 seconds. If the screen goes dark, wake it without unlocking and check whether the controls disappeared before or after Play. Tap the episode title on the Lock Screen and in Control Center, and note which app opens.
2. Repeat with a downloaded episode offline, with AirPods and from Control Center. Check skip and rewind. Pause, switch apps and return to Soundkeep. It should stay paused. Also let one episode finish with another queued and listen for the next one. Start another audio app and confirm Soundkeep stays quiet.
3. For silence, open Soundkeep from its icon and check **Settings → Playback events** before pressing Play again. Record whether sound returned when the app opened. Separately tap the title while paused and while playing to check which app iOS opens. Keep the installed app and its local downloads intact.
4. Scroll a long **Saved → Shows** list, dismiss the keyboard after a search, rotate the phone and minimize Now Playing. Check that the last show scrolls above the mini player, the tabs stay at the bottom and the header clears the clock.
5. Create a list and add a show with Select or drag and drop.
6. Choose songs with **Add from Files**, play one after an offline relaunch, then optionally upload it to the server.

In the normal build, `remote-play` means Soundkeep received Play. `media-play` records a change in the audio element. Each line ends with the keep-alive state, such as `running` or `suspended`. `keepalive-start` means the quiet Web Audio signal is holding the audio session, including through a Lock Screen pause. `keepalive-stop` means that signal ended after an in-app pause, the end of the queue, or two hours paused. `keepalive-lost` means iOS or another app stopped the signal. If the clock stays frozen in the background, `resume-retry` means Soundkeep paused and tried Play once more at the pause point. A clock that is still moving is left alone. Look for `resumed` if the clock advances steadily or `resume-stalled` if Soundkeep pauses after the retry. Only listening confirms audible output.

If you see `pagehide` followed by a new `launch`, compare the two positions. Soundkeep should reopen paused near the last saved second. These events indicate a new page load but cannot tell which app iOS opened from the Lock Screen. For a natural end, look for `ended` followed by `queue-next` or `queue-end`.

For a comparison build in a test checkout, set `VITE_TEST_NATIVE_CONTROLS=1` for both `npm run build` and `node test/player.mjs`. This leaves Play and Pause to the browser, keeps the other controls and metadata, and turns the quiet keep-alive signal off. Expect media element events without `remote-play` or `remote-pause`. Repeat the same iPhone checks with the same source. Unset the variable and rebuild for the normal Soundkeep controls.

## Desktop installation

Installation builds Soundkeep from source and may take several minutes. You need an internet connection, Rust and Cargo, and the build tools for your operating system. The installer explains any missing dependencies.

## Windows

Open the `scripts` folder and double-click **install-windows.cmd**. Follow the prompts, then open **Soundkeep** from the Start menu. The installer can offer to install Rust and the Microsoft C++ build tools through Windows Package Manager.

If you are already in PowerShell in the `scripts` folder, run this command instead.

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
```

Windows may open `install.ps1` in a text editor when it is double-clicked, and PowerShell's execution policy may prevent `.\install.ps1` from running directly. The command above applies the policy change only to the installer process.

To uninstall, open **Settings → Apps → Installed apps**, find Soundkeep, and choose **Uninstall**. Your playlists, settings, and downloads are kept.

To remove those files as well, run this in PowerShell before uninstalling from Settings.

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\Programs\Soundkeep\install.ps1" -Uninstall -DeleteData
```

## Linux

Open a terminal in this folder and run the installer.

```sh
bash scripts/install.sh
```

The installer can offer to install Rust and the required development packages. Installing system packages requires `sudo`. Open **Soundkeep** from your application menu after installation.

To uninstall, run the installed helper.

```sh
~/.local/bin/uninstall-soundkeep
```

Your playlists, settings, and downloads are kept unless you choose to remove them.
To remove them without a prompt, run `~/.local/bin/uninstall-soundkeep --delete-data --no-prompt`.

## macOS

Install Rust and the Xcode command line tools, then open a terminal in this folder and run the installer.

```sh
bash scripts/install.sh
```

Open **Soundkeep** from `~/Applications` in Finder or search for it with Spotlight. To uninstall, move `~/Applications/Soundkeep.app` to Trash. Your playlists, settings, and downloads are kept.

## Updating

Soundkeep checks the project folder it was built from at startup and every 30 seconds. A newer version or changed source files at the same version will show **Update available** beside the version in the footer. Click the version to see release notes or choose **Check now**.

Choose **Update and restart** to install. On Windows you can keep using the player while it builds. Soundkeep saves the queue and playback position before restarting. Your existing Start menu and taskbar shortcuts continue to open the installed copy.

To upgrade an installation older than 0.5.0, run the installer once from this project folder. If you move the project, run the installer from its new location to reconnect future updates.
