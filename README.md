# Soundkeep

Soundkeep is a music and podcast player. Install it from this project folder to add it to your application menu.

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
