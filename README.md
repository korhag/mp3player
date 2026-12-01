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

After updating this project folder, run the installer again. Soundkeep can also offer to install a newer version found in the project folder when it starts.
