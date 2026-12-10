# Runs from a unique staging folder after the player has prepared a release.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][int]$CallerId,
    [Parameter(Mandatory)][string]$Fingerprint
)
$ErrorActionPreference = 'Stop'
$stage = Get-Item -LiteralPath $PSScriptRoot
$install = Join-Path $env:LOCALAPPDATA 'Programs\Soundkeep'
if ($stage.Parent.FullName -ne $install -or $stage.Name -notlike '.soundkeep-update-*' -or
    ($stage.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Invalid Soundkeep update staging folder.'
}
$exe = Join-Path $install 'soundkeep.exe'
$candidate = Join-Path $stage.FullName 'soundkeep.exe'
$backup = Join-Path $stage.FullName 'previous.exe'
$ready = Join-Path $stage.FullName 'ready.txt'
$errorPath = Join-Path $install 'update-error.txt'
$originalHash = [IO.File]::ReadAllText((Join-Path $stage.FullName 'installed.sha256')).Trim()
$candidateHash = [IO.File]::ReadAllText((Join-Path $stage.FullName 'candidate.sha256')).Trim()
$swapped = $false
$authorized = $false
$started = $false
$replacement = $null
$lock = $null

function Test-FileHash([string]$Path, [string]$Expected) {
    if (-not [IO.File]::Exists($Path)) { return $false }
    $stream = [IO.File]::OpenRead($Path)
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $hash = [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '')
        return $hash -eq $Expected
    } finally {
        $stream.Dispose()
        $sha.Dispose()
    }
}

function Start-Player([string]$Arguments) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = $exe
    $start.WorkingDirectory = $install
    $start.Arguments = $Arguments
    $start.UseShellExecute = $false
    return [Diagnostics.Process]::Start($start)
}

function Start-OriginalPlayer {
    if (Test-FileHash $exe $originalHash) {
        $players = @(Get-Process -Name 'soundkeep' -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe })
        if ($players.Count -eq 0) {
            $null = Start-Player ''
        }
    }
}

try {
    $lock = [IO.FileStream]::new((Join-Path $install '.soundkeep-update.lock'), [IO.FileMode]::OpenOrCreate,
        [IO.FileAccess]::ReadWrite, [IO.FileShare]::None, 1, [IO.FileOptions]::DeleteOnClose)
    # Until the player saves its session and writes "apply", it owns the staging
    # folder. A closed pipe cancels the handoff without replacing anything.
    [IO.File]::WriteAllText((Join-Path $stage.FullName 'waiting.txt'), '')
    if ([Console]::In.ReadLine() -cne 'apply') { return }
    $authorized = $true
    $caller = Get-Process -Id $CallerId -ErrorAction SilentlyContinue
    if ($caller -and $caller.Path -eq $exe -and -not $caller.WaitForExit(60000)) {
        throw 'The player was still running. Close it and retry.'
    }
    if (-not (Test-FileHash $exe $originalHash)) {
        throw 'The installed player changed after the update was prepared. Check again.'
    }
    if (-not (Test-FileHash $candidate $candidateHash)) {
        throw 'The prepared update is incomplete. Check again.'
    }
    [IO.File]::Replace($candidate, $exe, $backup)
    $swapped = $true
    $replacement = Start-Player ('--update-ready "{0}"' -f $ready)
    $timer = [Diagnostics.Stopwatch]::StartNew()
    while (-not $replacement.HasExited -and $timer.Elapsed.TotalSeconds -lt 60) {
        if ([IO.File]::Exists($ready)) {
            # The new player writes the acknowledgement after opening its window.
            try { $started = [IO.File]::ReadAllText($ready).Trim() -ceq $Fingerprint } catch [IO.IOException] {}
            if ($started) { break }
        }
        Start-Sleep -Milliseconds 200
    }
    if (-not $started) { throw 'The updated player did not open successfully.' }
} catch {
    $failure = $_.Exception.Message
    if (-not $authorized) {
        [IO.File]::WriteAllText((Join-Path $stage.FullName 'prepare-error.txt'), $failure)
        return
    }
    if ($swapped) {
        try {
            # Only this helper's own, unacknowledged replacement may be stopped.
            if ($replacement -and -not $replacement.HasExited) {
                $null = $replacement.CloseMainWindow()
                if (-not $replacement.WaitForExit(3000)) {
                    $replacement.Kill()
                    $replacement.WaitForExit()
                }
            }
            if (-not (Test-FileHash $exe $candidateHash) -or -not (Test-FileHash $backup $originalHash)) {
                throw 'The installed executable or recovery copy changed.'
            }
            [IO.File]::Replace($backup, $exe, [NullString]::Value)
            $swapped = $false
            $failure += ' Your previous version was restored.'
        } catch {
            $failure += " Recovery copy: $backup. $($_.Exception.Message)"
        }
    }
    [IO.File]::WriteAllText($errorPath, $failure)
    Start-OriginalPlayer
} finally {
    if ($lock) { $lock.Dispose() }
}

if ($started) {
    # Preserve per-user shell registration while refreshing its displayed version.
    try {
        Copy-Item -LiteralPath (Join-Path $stage.FullName 'install.ps1') -Destination (Join-Path $install 'install.ps1') -Force
        $key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Soundkeep'
        $registration = Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue
        if ($registration -and $registration.InstallLocation -eq $install) {
            $binary = Get-Item -LiteralPath $exe
            Set-ItemProperty -LiteralPath $key -Name DisplayVersion -Value $binary.VersionInfo.ProductVersion
            Set-ItemProperty -LiteralPath $key -Name EstimatedSize -Value ([int]($binary.Length / 1KB))
        }
    } catch {
        [IO.File]::WriteAllText($errorPath, "The player was updated, but Windows install details could not be refreshed: $($_.Exception.Message)")
    }
}

# Leave the recovery binary in place if Windows could not restore it.
if ($started -or -not $swapped) {
    foreach ($name in @('previous.exe', 'soundkeep.exe', 'ready.txt', 'waiting.txt', 'installed.sha256', 'candidate.sha256', 'install.ps1', 'apply-update.ps1')) {
        [IO.File]::Delete((Join-Path $stage.FullName $name))
    }
    [IO.Directory]::Delete($stage.FullName)
}
