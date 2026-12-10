# ------------------------------------------------------------
# Script: install.ps1
# Purpose: Builds the release player and installs it for the
#          current Windows user. No administrator rights.
#
# Run scripts\install-windows.cmd, or use:
#   powershell -NoProfile -ExecutionPolicy Bypass -File scripts\install.ps1
# Re-run to upgrade. -FromApp is used by the in-app updater.
# The installed copy also supports -Uninstall and -DeleteData.
# ------------------------------------------------------------

[CmdletBinding()]
param(
    [switch]$Desktop,
    [switch]$NoPrompt,
    [switch]$FromApp,
    [string]$StageUpdate,
    [switch]$Uninstall,
    [switch]$DeleteData
)

if ($FromApp -or $StageUpdate) {
    $NoPrompt = $true
}

$ErrorActionPreference = "Stop"

trap {
    if ($StageUpdate) {
        # A single, unwrapped diagnostic is readable by the running player.
        [Console]::Error.WriteLine("Soundkeep update error: " + $_.Exception.Message)
        exit 1
    }
    break
}

# Keep this list in sync with EXTENSIONS in src/config.rs.
$AudioExtensions = @(
    ".mp3", ".flac", ".ogg", ".opus", ".wav", ".aac",
    ".m4a", ".mp4", ".alac", ".aiff", ".aif", ".caf"
)

$Root = Split-Path -Parent $PSScriptRoot
$InstallDir = Join-Path $env:LOCALAPPDATA "Programs\Soundkeep"
$ProgId = "Soundkeep.AudioFile"
$AppName = "Soundkeep"

if ($StageUpdate) {
    $stage = Get-Item -LiteralPath $StageUpdate -ErrorAction Stop
    if (-not $stage.PSIsContainer -or $stage.Parent.FullName -ne $InstallDir -or
        $stage.Name -notlike '.soundkeep-update-*' -or ($stage.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Invalid Soundkeep update staging folder."
    }
}

function Test-Interactive {
    return (-not $NoPrompt) -and [Environment]::UserInteractive -and -not [Console]::IsInputRedirected
}

function Ask-Yes([string]$Prompt) {
    if (-not (Test-Interactive)) {
        return $false
    }
    $answer = Read-Host "$Prompt [y/N]"
    return $answer -match "^[yY]"
}

# Uninstall must run without access to the project checkout.
if ($Uninstall) {
    $exe = Join-Path $InstallDir "soundkeep.exe"
    $running = @(Get-Process -Name "soundkeep" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe })
    if ($running.Count -gt 0) {
        $running | Stop-Process -Force
        $running | Wait-Process -Timeout 10 -ErrorAction SilentlyContinue
    }

    $dataDir = $null
    if ($DeleteData -and (Test-Path -LiteralPath $exe)) {
        $printed = & $exe --print-data-dir 2>$null
        if ($LASTEXITCODE -eq 0 -and $printed) {
            $dataDir = "$printed".Trim()
        }
    }
    if (-not $dataDir) {
        $dataDir = Join-Path $env:LOCALAPPDATA "Soundkeep\Soundkeep\data"
    }
    foreach ($extension in $AudioExtensions) {
        $openWith = "HKCU:\Software\Classes\$extension\OpenWithProgids"
        if (Test-Path $openWith) {
            Remove-ItemProperty -Path $openWith -Name $ProgId -ErrorAction SilentlyContinue
        }
        $explorer = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$extension\OpenWithProgids"
        if (Test-Path $explorer) {
            Remove-ItemProperty -Path $explorer -Name $ProgId -ErrorAction SilentlyContinue
        }
    }
    Remove-Item -Path "HKCU:\Software\Classes\$ProgId" -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -Path "HKCU:\Software\Classes\Applications\soundkeep.exe" -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item -Path "HKCU:\Software\Soundkeep" -Recurse -Force -ErrorAction SilentlyContinue
    Remove-ItemProperty -Path "HKCU:\Software\RegisteredApplications" -Name $AppName -ErrorAction SilentlyContinue
    Remove-Item -Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Soundkeep" -Recurse -Force -ErrorAction SilentlyContinue
    $startLink = Join-Path ([Environment]::GetFolderPath("Programs")) "Soundkeep.lnk"
    $legacyStartLink = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\Soundkeep.lnk"
    $desktopLink = Join-Path ([Environment]::GetFolderPath("Desktop")) "Soundkeep.lnk"
    Remove-Item -LiteralPath $startLink, $legacyStartLink, $desktopLink -Force -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $InstallDir) {
        Remove-Item -LiteralPath $InstallDir -Recurse -Force
    }
    if ($DeleteData -and (Test-Path -LiteralPath $dataDir)) {
        Remove-Item -LiteralPath $dataDir -Recurse -Force
        Write-Host "Deleted playlists and settings: $dataDir"
    } elseif (Test-Path -LiteralPath $dataDir) {
        Write-Host "Kept playlists and settings: $dataDir"
    }
    Write-Host "Soundkeep was removed."
    exit 0
}

function Refresh-CargoPath {
    $cargoHome = Join-Path $env:USERPROFILE ".cargo\bin"
    if (Test-Path (Join-Path $cargoHome "cargo.exe")) {
        $env:Path = "$cargoHome;" + $env:Path
    }
}

Write-Host "Soundkeep install"
Write-Host "Project: $Root"

Refresh-CargoPath
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "Rust (cargo) was not found."
    if ($StageUpdate) { throw "Install Rust and Cargo, then retry the update." }
    $installRust = $NoPrompt -or (Ask-Yes "Install Rust with winget now?")
    if (-not $NoPrompt -and -not $installRust) {
        throw "cargo is required. Install Rust from https://rustup.rs and run this script again."
    }
    if ($NoPrompt -and -not (Get-Command winget -ErrorAction SilentlyContinue)) {
        throw "cargo is required and winget is not available."
    }
    winget install --id Rustlang.Rustup -e --accept-package-agreements --accept-source-agreements
    Refresh-CargoPath
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "cargo is still not on PATH. Open a new terminal and run this script again."
    }
}

function Test-MsvcBuildTools {
    if (Get-Command link.exe -ErrorAction SilentlyContinue) {
        return $true
    }

    # Rust can find a Visual Studio installation even when link.exe is not on PATH.
    $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path -LiteralPath $vswhere)) {
        return $false
    }
    $installation = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    return $LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace(($installation | Out-String))
}

$buildTarget = $env:CARGO_BUILD_TARGET
if (-not $buildTarget) {
    # Cargo configuration may select a target other than rustc's host. Let Cargo
    # handle that case instead of requiring MSVC for a different target.
    $cargoConfigDirs = @()
    $dir = Get-Item -LiteralPath $Root
    while ($null -ne $dir) {
        $cargoConfigDirs += Join-Path $dir.FullName ".cargo"
        $dir = $dir.Parent
    }
    if ($env:CARGO_HOME) {
        $cargoConfigDirs += $env:CARGO_HOME
    } else {
        $cargoConfigDirs += Join-Path $env:USERPROFILE ".cargo"
    }
    $hasCargoConfig = $false
    foreach ($configDir in $cargoConfigDirs) {
        if ((Test-Path -LiteralPath (Join-Path $configDir "config")) -or
            (Test-Path -LiteralPath (Join-Path $configDir "config.toml"))) {
            $hasCargoConfig = $true
            break
        }
    }
    $rustVersion = & rustc -vV
    if ($LASTEXITCODE -ne 0) {
        throw "Could not determine the Rust build target. Check that rustc is installed and run the installer again."
    }
    $hostLine = $rustVersion | Where-Object { $_ -like 'host: *' } | Select-Object -First 1
    if (-not $hostLine) {
        throw "Could not determine the Rust build target. Check that rustc is installed and run the installer again."
    }
    $buildTarget = $hostLine.Substring(6).Trim()
    if ($hasCargoConfig) {
        $buildTarget = ""
    }
}

if ($buildTarget -match 'msvc' -and -not (Test-MsvcBuildTools)) {
    Write-Host "Microsoft C++ Build Tools are required to build Soundkeep."
    Write-Host "The download is several GB and Windows may ask for administrator permission."
    $canInstall = Get-Command winget -ErrorAction SilentlyContinue
    if ($canInstall -and (Ask-Yes "Install Visual Studio Build Tools with the C++ workload now?")) {
        winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --accept-package-agreements --accept-source-agreements --override '--passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --wait --norestart'
        $installExitCode = $LASTEXITCODE
        if ($installExitCode -eq 3010) {
            throw "Build Tools were installed and Windows needs to restart. Restart Windows, then run this installer again."
        }
        if ($installExitCode -ne 0) {
            throw "Visual Studio Build Tools installation failed (exit code $installExitCode). Open Visual Studio Installer and install the Desktop development with C++ workload, then run this installer again."
        }
        if (-not (Test-MsvcBuildTools)) {
            throw "The C++ Build Tools were not detected after installation. Open Visual Studio Installer and install the Desktop development with C++ workload, then run this installer again."
        }
    } else {
        throw "Install Visual Studio Build Tools with the Desktop development with C++ workload from https://visualstudio.microsoft.com/visual-cpp-build-tools/, then run this installer again."
    }
}

# Compiling iced needs several GB. If the project drive is tight, build elsewhere.
$projectDrive = (Get-Item $Root).PSDrive.Name
$projectFree = (Get-PSDrive $projectDrive).Free
$targetDir = Join-Path $Root "target"
if ($projectFree -lt 10GB) {
    $roomy = Get-PSDrive -PSProvider FileSystem |
        Where-Object { $_.Free -gt 10GB -and $_.Name -ne $projectDrive } |
        Sort-Object Free -Descending |
        Select-Object -First 1
    if (-not $roomy) {
        throw "Need about 10 GB free to compile. Free some space and run this script again."
    }
    $targetDir = Join-Path "$($roomy.Name):\" "soundkeep-build"
    Write-Host "Low disk space on ${projectDrive}:. Building in $targetDir"
}
New-Item -ItemType Directory -Force -Path $targetDir | Out-Null
$env:CARGO_TARGET_DIR = $targetDir
$tempBuild = Join-Path $targetDir "tmp"
New-Item -ItemType Directory -Force -Path $tempBuild | Out-Null
$env:TEMP = $tempBuild
$env:TMP = $tempBuild

Write-Host "Building release binary..."
Push-Location $Root
try {
    # Cargo reports the actual binary path even when a target triple is configured.
    $builtExe = $null
    cargo build --release --locked --bin soundkeep --message-format=json-render-diagnostics | ForEach-Object {
        $event = ConvertFrom-Json $_
        if ($event.reason -eq 'compiler-artifact' -and $event.target.name -eq 'soundkeep' -and $event.executable) {
            $builtExe = $event.executable
        }
    }
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release failed with exit code $LASTEXITCODE"
    }
}
finally {
    Pop-Location
}

if (-not $builtExe -or -not (Test-Path -LiteralPath $builtExe -PathType Leaf)) {
    throw "The build finished without a Soundkeep executable."
}

if ($StageUpdate) {
    $candidate = Join-Path $stage.FullName 'soundkeep.exe'
    Copy-Item -LiteralPath $builtExe -Destination $candidate
    Copy-Item -LiteralPath $PSCommandPath -Destination (Join-Path $stage.FullName 'install.ps1')
    foreach ($entry in @(@('installed.sha256', (Join-Path $InstallDir 'soundkeep.exe')), @('candidate.sha256', $candidate))) {
        $stream = [IO.File]::OpenRead($entry[1])
        $sha = [Security.Cryptography.SHA256]::Create()
        try {
            $hash = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '')
            [IO.File]::WriteAllText((Join-Path $stage.FullName $entry[0]), $hash)
        } finally {
            $stream.Dispose()
            $sha.Dispose()
        }
    }
    return
}

$version = "0.1.0"
$cargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
    $version = $Matches[1]
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$exe = Join-Path $InstallDir "soundkeep.exe"
$icon = Join-Path $InstallDir "soundkeep.ico"

# Let the player save playback and settings before replacing its executable.
$running = @(Get-Process -Name "soundkeep" -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe })
foreach ($player in $running) {
    if (-not $player.HasExited) {
        $null = $player.CloseMainWindow()
        if (-not $player.WaitForExit(10000)) {
            throw "Close the running Soundkeep window and run the installer again."
        }
    }
}

$stagedExe = Join-Path $InstallDir ('.soundkeep-install-' + [guid]::NewGuid() + '.exe')
try {
    Copy-Item -LiteralPath $builtExe -Destination $stagedExe
    if ([IO.File]::Exists($exe)) {
        [IO.File]::Replace($stagedExe, $exe, [NullString]::Value)
    } else {
        [IO.File]::Move($stagedExe, $exe)
    }
} finally {
    if ([IO.File]::Exists($stagedExe)) { [IO.File]::Delete($stagedExe) }
}
Copy-Item (Join-Path $Root "assets\icon.ico") $icon -Force
Copy-Item -LiteralPath $PSCommandPath -Destination (Join-Path $InstallDir "install.ps1") -Force
$oldUninstaller = Join-Path $InstallDir "uninstall.ps1"
if (Test-Path -LiteralPath $oldUninstaller) { Remove-Item -LiteralPath $oldUninstaller -Force }

if (-not $Desktop -and (Test-Interactive)) {
    $Desktop = Ask-Yes "Also create a desktop shortcut?"
}

function New-Shortcut([string]$ShortcutPath, [string]$Target) {
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($ShortcutPath)
    $shortcut.TargetPath = $Target
    $shortcut.WorkingDirectory = $InstallDir
    $shortcut.IconLocation = "$exe,0"
    $shortcut.Description = "Minimalist music player"
    $shortcut.Save()
}

$startMenu = [Environment]::GetFolderPath("Programs")
New-Item -ItemType Directory -Force -Path $startMenu | Out-Null
New-Shortcut (Join-Path $startMenu "Soundkeep.lnk") $exe
$desktopLink = Join-Path ([Environment]::GetFolderPath("Desktop")) "Soundkeep.lnk"
if ($Desktop -or (Test-Path -LiteralPath $desktopLink)) {
    New-Shortcut $desktopLink $exe
}

$command = "`"$exe`" `"%1`""
$progPath = "HKCU:\Software\Classes\$ProgId"
New-Item -Path $progPath -Force | Out-Null
Set-Item -Path $progPath -Value "Audio file"
New-Item -Path "$progPath\DefaultIcon" -Force | Out-Null
Set-Item -Path "$progPath\DefaultIcon" -Value "$icon,0"
New-Item -Path "$progPath\shell\open\command" -Force | Out-Null
Set-Item -Path "$progPath\shell\open\command" -Value $command

$appKey = "HKCU:\Software\Classes\Applications\soundkeep.exe"
New-Item -Path $appKey -Force | Out-Null
New-ItemProperty -Path $appKey -Name "FriendlyAppName" -Value $AppName -PropertyType String -Force | Out-Null
New-Item -Path "$appKey\shell\open\command" -Force | Out-Null
Set-Item -Path "$appKey\shell\open\command" -Value $command
New-Item -Path "$appKey\SupportedTypes" -Force | Out-Null

$capabilities = "HKCU:\Software\Soundkeep\Capabilities"
New-Item -Path $capabilities -Force | Out-Null
New-ItemProperty -Path $capabilities -Name "ApplicationName" -Value $AppName -PropertyType String -Force | Out-Null
New-ItemProperty -Path $capabilities -Name "ApplicationDescription" -Value "Minimalist music player" -PropertyType String -Force | Out-Null
New-Item -Path "$capabilities\FileAssociations" -Force | Out-Null

foreach ($extension in $AudioExtensions) {
    $extKey = "HKCU:\Software\Classes\$extension"
    New-Item -Path "$extKey\OpenWithProgids" -Force | Out-Null
    New-ItemProperty -Path "$extKey\OpenWithProgids" -Name $ProgId -Value "" -PropertyType String -Force | Out-Null

    $explorerKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\$extension\OpenWithProgids"
    New-Item -Path $explorerKey -Force | Out-Null
    try {
        New-ItemProperty -Path $explorerKey -Name $ProgId -Value ([byte[]]@()) -PropertyType Binary -Force | Out-Null
    } catch {
        Write-Warning "Could not register Explorer Open With for $extension"
    }

    New-ItemProperty -Path "$appKey\SupportedTypes" -Name $extension -Value "" -PropertyType String -Force | Out-Null
    New-ItemProperty -Path "$capabilities\FileAssociations" -Name $extension -Value $ProgId -PropertyType String -Force | Out-Null
}

$registered = "HKCU:\Software\RegisteredApplications"
New-Item -Path $registered -Force | Out-Null
New-ItemProperty -Path $registered -Name $AppName -Value "Software\Soundkeep\Capabilities" -PropertyType String -Force | Out-Null

$uninstallKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Soundkeep"
New-Item -Path $uninstallKey -Force | Out-Null
$uninstallCommand = "powershell.exe -NoProfile -ExecutionPolicy Bypass -File `"$InstallDir\install.ps1`" -Uninstall -NoPrompt"
$sizeKb = [int]((Get-Item $exe).Length / 1KB)
New-ItemProperty -Path $uninstallKey -Name "DisplayName" -Value $AppName -PropertyType String -Force | Out-Null
New-ItemProperty -Path $uninstallKey -Name "DisplayVersion" -Value $version -PropertyType String -Force | Out-Null
New-ItemProperty -Path $uninstallKey -Name "Publisher" -Value $AppName -PropertyType String -Force | Out-Null
New-ItemProperty -Path $uninstallKey -Name "InstallLocation" -Value $InstallDir -PropertyType String -Force | Out-Null
New-ItemProperty -Path $uninstallKey -Name "UninstallString" -Value $uninstallCommand -PropertyType String -Force | Out-Null
New-ItemProperty -Path $uninstallKey -Name "DisplayIcon" -Value $exe -PropertyType String -Force | Out-Null
New-ItemProperty -Path $uninstallKey -Name "NoModify" -Value 1 -PropertyType DWord -Force | Out-Null
New-ItemProperty -Path $uninstallKey -Name "NoRepair" -Value 1 -PropertyType DWord -Force | Out-Null
New-ItemProperty -Path $uninstallKey -Name "EstimatedSize" -Value $sizeKb -PropertyType DWord -Force | Out-Null

if (-not ("SoundkeepShellNotify" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class SoundkeepShellNotify {
    [DllImport("shell32.dll")]
    public static extern void SHChangeNotify(int eventId, uint flags, IntPtr item1, IntPtr item2);
}
"@
}
# SHCNE_ASSOCCHANGED tells Explorer to reload file associations.
[SoundkeepShellNotify]::SHChangeNotify(0x08000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)

if ($FromApp) {
    Start-Process -FilePath $exe
}

Write-Host ""
Write-Host "Installed $AppName $version"
Write-Host "Program: $exe"
Write-Host "Open it from the Start Menu, or right-click an audio file -> Open with -> Soundkeep."
Write-Host "Windows does not let an installer set the default app. Choose 'Always' once in Open with."
Write-Host "To remove it, open Windows Settings > Apps > Installed apps."
