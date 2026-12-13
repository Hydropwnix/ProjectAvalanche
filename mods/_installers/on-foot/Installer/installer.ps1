# Installer for On-foot, a Project Avalanche mod by Hydropwnix.
# Started by Windows\INSTALL.bat and Windows\UNINSTALL.bat:  installer.ps1 -Mode install|uninstall
param([string]$Mode = "install")

$ErrorActionPreference = "Stop"
$Here = Split-Path -Parent $MyInvocation.MyCommand.Path
$AppData = Join-Path $env:LOCALAPPDATA "Project Avalanche"
$ModsDir = Join-Path $AppData "Mods"
$ModsToml = Join-Path $AppData "mods.toml"
$Remember = Join-Path $AppData "hydropwnix-game-folder.txt"
# The official Project Avalanche build the game update is made from (v0.4.4).
$BaseBuild = "55c9b4b1ef1ae55ca06fc9e79a57cac24f0df6a0"
$BaseVersion = "v0.4.4"
# This game update's own number (newer updates have bigger numbers): an older package never replaces a newer one.
$UpdateNumber = 20261231
$StampName = "hydropwnix-game-update.txt"
$Title = "On-foot"
$Package = Split-Path -Parent $Here
$Utf8 = New-Object System.Text.UTF8Encoding $false

# Every Hydropwnix mod folder (in %LOCALAPPDATA%\Project Avalanche\Mods) and the package it comes from.
$AllMods = [ordered]@{
    "avalanche-menu"         = "Cheat Menu"
    "custom-music"           = "Custom Music Player"
    "custom-menu-background" = "Custom Menu Background"
    "skip-intros"            = "Skip Intros"
    "custom-event-menus"     = "Custom Event Menus"
    "hidden-maps"            = "Hidden Maps"
    "hd-icons"               = "HD Icons"
    "enhanced-menus"         = "Enhanced Menus"
    "on-foot"                = "On-foot"
}
# ------------------------------------------------------------------------------------------------ helpers ----
function Say([string]$Text, [string]$Color = "Gray") { Write-Host $Text -ForegroundColor $Color }
function Step([string]$Text) { Write-Host ""; Write-Host ">> $Text" -ForegroundColor Cyan }
function Good([string]$Text) { Write-Host "   OK  $Text" -ForegroundColor Green }
function Warn([string]$Text) { Write-Host "   !   $Text" -ForegroundColor Yellow }
function Fail([string]$Text) { Write-Host ""; Write-Host "   X   $Text" -ForegroundColor Red; throw "stopped" }

function Ask-YesNo([string]$Question) {
    while ($true) {
        $a = Read-Host "   $Question [Y/N]"
        if ($a -match '^\s*[Yy]') { return $true }
        if ($a -match '^\s*[Nn]') { return $false }
    }
}

function Wait-GameClosed {
    while (Get-Process -Name "avalanche-game" -ErrorAction SilentlyContinue) {
        Warn "Project Avalanche is running. Close the game, then press Enter."
        Read-Host | Out-Null
    }
}

function Require-GameData {
    if (-not (Test-Path $AppData)) {
        Fail ("Project Avalanche isn't set up on this PC yet (no folder $AppData).`n" +
              "       Start Project Avalanche once, set up your game data and get to the main menu, then run this again.")
    }
    New-Item -ItemType Directory -Path $ModsDir -Force | Out-Null
}

function Copy-Unblocked([string]$From, [string]$To) {
    Copy-Item -LiteralPath $From -Destination $To -Recurse -Force
    Get-ChildItem -LiteralPath $To -Recurse -File -ErrorAction SilentlyContinue | Unblock-File -ErrorAction SilentlyContinue
    if (Test-Path -LiteralPath $To -PathType Leaf) { Unblock-File -LiteralPath $To -ErrorAction SilentlyContinue }
}

# ----------------------------------------------------------------------------------------- the game folder ----
function Test-GameFolder([string]$Dir) {
    return ($Dir -and (Test-Path -LiteralPath (Join-Path $Dir "avalanche-game.exe")))
}

function Pick-Folder {
    Add-Type -AssemblyName System.Windows.Forms
    $dlg = New-Object System.Windows.Forms.FolderBrowserDialog
    $dlg.Description = "Pick the Project Avalanche folder (the one with 'Project Avalanche.exe' and 'avalanche-game.exe' in it)"
    $dlg.ShowNewFolderButton = $false
    if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { return $dlg.SelectedPath }
    return $null
}

function Find-GameFolder {
    if (Test-Path $Remember) {
        $d = (Get-Content -LiteralPath $Remember -Raw).Trim()
        if (Test-GameFolder $d) {
            Say "   Your game folder (from last time): $d"
            if (Ask-YesNo "Use this folder?") { return $d }
        }
    }
    Say "   Looking for Project Avalanche on this PC (a few seconds)..."
    $packageRoot = $Package
    $roots = @(
        (Split-Path -Parent $packageRoot),
        (Join-Path $env:USERPROFILE "Desktop"),
        (Join-Path $env:USERPROFILE "Downloads"),
        (Join-Path $env:USERPROFILE "Documents"),
        (Join-Path $env:USERPROFILE "Games"),
        (Join-Path $env:LOCALAPPDATA "Programs"),
        "C:\Games", "D:\Games", "E:\Games", "C:\Program Files", "C:\Program Files (x86)"
    ) | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -Unique
    $found = @()
    foreach ($r in $roots) {
        $found += Get-ChildItem -LiteralPath $r -Filter "avalanche-game.exe" -File -Recurse -Depth 5 -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -notlike "$packageRoot*" -and $_.DirectoryName -notlike "*\deps" -and $_.DirectoryName -notlike "*\Game Update" } |
            ForEach-Object { $_.DirectoryName }
    }
    $found = @($found | Select-Object -Unique)
    if ($found.Count -gt 0) {
        Say ""
        Say "   Found Project Avalanche in:"
        for ($i = 0; $i -lt $found.Count; $i++) { Say ("     {0}) {1}" -f ($i + 1), $found[$i]) "White" }
        Say "     0) Somewhere else (pick the folder myself)" "White"
        while ($true) {
            $a = Read-Host "   Which one? Type its number"
            $n = 0
            if ([int]::TryParse($a, [ref]$n)) {
                if ($n -ge 1 -and $n -le $found.Count) { return $found[$n - 1] }
                if ($n -eq 0) { break }
            }
        }
    } else {
        Warn "Couldn't find it by myself."
    }
    while ($true) {
        Say "   A window opens: pick the folder Project Avalanche is in (with 'Project Avalanche.exe' in it)."
        $d = Pick-Folder
        if (-not $d) { Fail "No folder picked." }
        if (Test-GameFolder $d) { return $d }
        Warn "There's no avalanche-game.exe in $d. Try again."
    }
}

function Get-GameFolder {
    Step "Finding your Project Avalanche folder"
    $d = Find-GameFolder
    Set-Content -LiteralPath $Remember -Value $d -Encoding UTF8 -ErrorAction SilentlyContinue
    Good "Game folder: $d"
    return $d
}

# ----------------------------------------------------------------------------------------- the game update ----
function Install-GameUpdate {
    $game = Get-GameFolder
    Step "Installing the game update (Project Avalanche $BaseVersion with On-foot and Enhanced Menus)"
    Wait-GameClosed
    $src = Join-Path $Package "Game Update\avalanche-game.exe"
    $dst = Join-Path $game "avalanche-game.exe"
    $backup = Join-Path $game "avalanche-game.original.exe"
    $stamp = Join-Path $game $StampName
    if ((Get-FileHash -LiteralPath $src).Hash -eq (Get-FileHash -LiteralPath $dst).Hash) {
        Set-Content -LiteralPath $stamp -Value $UpdateNumber -Encoding ASCII -ErrorAction SilentlyContinue
        Good "Already installed."
        return
    }
    # A newer update from another Hydropwnix package is kept (it has everything this one has).
    $installed = 0
    if (Test-Path -LiteralPath $stamp) { [int]::TryParse((Get-Content -LiteralPath $stamp -Raw).Trim(), [ref]$installed) | Out-Null }
    if ($installed -gt $UpdateNumber) {
        Good "A newer game update ($installed) is already installed by another package: kept."
        return
    }
    $readme = Join-Path $game "README.txt"
    if (Test-Path -LiteralPath $readme) {
        $m = Select-String -LiteralPath $readme -Pattern 'test build ([0-9a-f]{40})' | Select-Object -First 1
        if ($m -and $m.Matches[0].Groups[1].Value -ne $BaseBuild) {
            Warn "This game update is made for Project Avalanche $BaseVersion, but this folder looks like a different version."
            Warn "Installing it anyway swaps the game for $BaseVersion with the mods' changes (your save and settings are kept)."
            if (-not (Ask-YesNo "Install it anyway?")) { Fail "Stopped: nothing was changed." }
        }
    }
    # The game there now is kept as the original, unless one is kept already. When it isn't the update installed last
    # (the launcher updated the game, say), both are kept: the older one as avalanche-game.original.old.exe.
    $ours = Join-Path $game "hydropwnix-game-update.hash"
    $lastOurs = if (Test-Path -LiteralPath $ours) { (Get-Content -LiteralPath $ours -Raw).Trim() } else { "" }
    $changed = $lastOurs -and ((Get-FileHash -LiteralPath $dst).Hash -ne $lastOurs)
    if ($changed -and (Test-Path -LiteralPath $backup)) {
        Move-Item -LiteralPath $backup -Destination (Join-Path $game "avalanche-game.original.old.exe") -Force
    }
    if (-not (Test-Path -LiteralPath $backup)) {
        Copy-Item -LiteralPath $dst -Destination $backup -Force
        Good "Your game as it was saved as avalanche-game.original.exe (the uninstaller can put it back)."
    }
    Copy-Unblocked $src $dst
    Set-Content -LiteralPath $stamp -Value $UpdateNumber -Encoding ASCII -ErrorAction SilentlyContinue
    Set-Content -LiteralPath $ours -Value (Get-FileHash -LiteralPath $dst).Hash -Encoding ASCII -ErrorAction SilentlyContinue
    Good "Game update installed."
}

function Restore-Game {
    $game = $null
    if (Test-Path $Remember) { $game = (Get-Content -LiteralPath $Remember -Raw).Trim() }
    if (-not (Test-GameFolder $game)) { $game = Find-GameFolder }
    $backup = Join-Path $game "avalanche-game.original.exe"
    if (-not (Test-Path -LiteralPath $backup)) {
        Warn "No saved original game in $game (avalanche-game.original.exe), so the game stays as it is."
        return
    }
    Wait-GameClosed
    Copy-Item -LiteralPath $backup -Destination (Join-Path $game "avalanche-game.exe") -Force
    Remove-Item -LiteralPath $backup -Force
    $stamp = Join-Path $game $StampName
    if (Test-Path -LiteralPath $stamp) { Remove-Item -LiteralPath $stamp -Force }
    $ours = Join-Path $game "hydropwnix-game-update.hash"
    if (Test-Path -LiteralPath $ours) { Remove-Item -LiteralPath $ours -Force }
    Good "The original game is back."
}

# ---------------------------------------------------------------------------------------------- the mods ----
function Register-Mod([string]$Name) {
    $text = ""
    if (Test-Path -LiteralPath $ModsToml) { $text = [IO.File]::ReadAllText($ModsToml) }
    if (-not $text.Trim()) { $text = "format = 1`n" }
    $esc = [regex]::Escape($Name)
    $block = '(?ms)(\[\[mods\]\][^\[]*?folder\s*=\s*"' + $esc + '"[^\[]*?enabled\s*=\s*)(true|false)'
    if ([regex]::IsMatch($text, $block)) {
        $text = [regex]::Replace($text, $block, '${1}true')
    } else {
        if (-not $text.EndsWith("`n")) { $text += "`n" }
        $text += "`n[[mods]]`nfolder = `"$Name`"`nenabled = true`n"
    }
    [IO.File]::WriteAllText($ModsToml, $text, $Utf8)
}

function Unregister-Mod([string]$Name) {
    if (-not (Test-Path -LiteralPath $ModsToml)) { return }
    $text = [IO.File]::ReadAllText($ModsToml)
    $esc = [regex]::Escape($Name)
    $text = [regex]::Replace($text, '(?ms)\r?\n?\[\[mods\]\][^\[]*?folder\s*=\s*"' + $esc + '"[^\[]*', "`n")
    [IO.File]::WriteAllText($ModsToml, ($text.TrimEnd() + "`n"), $Utf8)
}

function Install-Mod([string]$Name) {
    Step "Installing the $Title mod"
    Require-GameData
    Wait-GameClosed
    $dst = Join-Path $ModsDir $Name
    if (Test-Path -LiteralPath $dst) { Remove-Item -LiteralPath $dst -Recurse -Force }
    Copy-Unblocked (Join-Path $Package "Mod\$Name") $dst
    Register-Mod $Name
    Good "Installed in $dst and switched on."
}

function Uninstall-Mod([string]$Name) {
    Step "Removing the $Title mod"
    Wait-GameClosed
    $dst = Join-Path $ModsDir $Name
    if (Test-Path -LiteralPath $dst) { Remove-Item -LiteralPath $dst -Recurse -Force }
    Unregister-Mod $Name
    Good "Removed."
}

# The Hydropwnix mods installed now (their names).
function Installed-Mods {
    $found = @()
    foreach ($k in $AllMods.Keys) {
        if (Test-Path -LiteralPath (Join-Path $ModsDir $k)) { $found += $AllMods[$k] }
    }
    return , $found
}


# --------------------------------------------------------------------------------------------------- start ----
try {
    Say ""
    Say "  ============================================================" "Cyan"
    Say "   $Title for Project Avalanche $BaseVersion, by Hydropwnix ($Mode)" "Cyan"
    Say "  ============================================================" "Cyan"
    if ($Mode -eq "install") {
        Require-GameData
        Install-GameUpdate
        Install-Mod "on-foot"
        Say ""
        Say "  ============================================================" "Green"
        Say "   Done! $Title is installed. Start Project Avalanche, stop on a" "Green"
        Say "   slope and press Y or Triangle (keyboard: B) to get off your board." "Green"
        Say "  ============================================================" "Green"
    } else {
        Uninstall-Mod "on-foot"
        Step "Putting back the game you had before"
        $others = Installed-Mods
        if ($others.Count -gt 0) {
            Warn ("These mods are installed and may need the game update: " + ($others -join ", ") + ".")
        }
        if (Ask-YesNo "Put back the game as it was before the game update?") { Restore-Game } else { Say "   The game update stays: it plays as always with the mod off." }
        Say ""
        Say "   Done: $Title is uninstalled." "Green"
    }
} catch {
    if ("$_" -ne "stopped") {
        Write-Host ""
        Write-Host "   X   Something went wrong: $_" -ForegroundColor Red
        Write-Host "       See IF SOMETHING GOES WRONG in README.txt." -ForegroundColor Red
    }
    exit 1
}
