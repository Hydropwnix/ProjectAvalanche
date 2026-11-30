# Installer for Hydropwnix's Project Avalanche mods.
# Started by INSTALL.bat / UNINSTALL.bat next to this folder:
#   installer.ps1 -Package cheatmenu|music|ui|skipintros|background|eventmenus|hiddenmaps|enhancedmenus -Mode install|uninstall
param(
    [Parameter(Mandatory = $true)][string]$Package,
    [string]$Mode = "install"
)

$ErrorActionPreference = "Stop"
$Here = Split-Path -Parent $MyInvocation.MyCommand.Path
$AppData = Join-Path $env:LOCALAPPDATA "Project Avalanche"
$ModsDir = Join-Path $AppData "Mods"
$ModsToml = Join-Path $AppData "mods.toml"
$Remember = Join-Path $AppData "hydropwnix-game-folder.txt"
# The official Project Avalanche build the game update is made from (v0.4.2).
$BaseBuild = "5e9dac6ed0d610667596c715a80cb2cb6f6df51e"
$BaseVersion = "v0.4.2"
# This game update's own number (newer updates have bigger numbers): an older package never replaces a newer one.
$UpdateNumber = 20261129
$StampName = "hydropwnix-game-update.txt"
$Utf8 = New-Object System.Text.UTF8Encoding $false

$Names = @{
    cheatmenu  = "Cheat Menu"
    music      = "Custom Music Player"
    ui         = "Clean UI & Fixes"
    skipintros = "Skip Intros"
    background = "Custom Menu Background"
    eventmenus = "Custom Event Menus"
    hiddenmaps = "Hidden Maps"
    enhancedmenus = "Enhanced Menus"
}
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
}
# The mods Enhanced Menus has in it (each one's own folder, removed when it's installed).
$InEnhancedMenus = @("skip-intros", "custom-event-menus", "hidden-maps", "hd-icons", "custom-rider-select", "rider-portraits")
$Title = $Names[$Package]
if (-not $Title) { throw "Unknown package: $Package" }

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
    $packageRoot = Split-Path -Parent $Here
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
            Where-Object { $_.FullName -notlike "$packageRoot*" -and $_.DirectoryName -notlike "*\deps" -and $_.DirectoryName -notlike "*\_installer*" } |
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
    Step "Installing the game update (Project Avalanche $BaseVersion + Hydropwnix's fixes and mod support)"
    Wait-GameClosed
    $src = Join-Path $Here "game-update\avalanche-game.exe"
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
            Warn "Installing it anyway swaps the game for $BaseVersion with the fixes (your save and settings are kept)."
            if (-not (Ask-YesNo "Install it anyway?")) { Fail "Stopped: nothing was changed." }
        }
    }
    # The game in the folder is the official one (not a Hydropwnix update) unless it's the update last installed:
    # an official game (a new version installed over an older update, say) is the one kept as the original.
    $ours = Join-Path $game "hydropwnix-game-update.hash"
    $current = (Get-FileHash -LiteralPath $dst).Hash
    $lastOurs = if (Test-Path -LiteralPath $ours) { (Get-Content -LiteralPath $ours -Raw).Trim() } else { "" }
    # (an older package keeps no record of its update: the folder's own README naming this version's build means the
    # official game was installed over it, so the game there now is the original)
    $official = $false
    if (-not $lastOurs -and (Test-Path -LiteralPath $readme)) {
        $b = Select-String -LiteralPath $readme -Pattern 'test build ([0-9a-f]{40})' | Select-Object -First 1
        $official = ($b -and $b.Matches[0].Groups[1].Value -eq $BaseBuild)
    }
    if (-not (Test-Path -LiteralPath $backup) -or ($lastOurs -and $current -ne $lastOurs) -or $official) {
        Copy-Item -LiteralPath $dst -Destination $backup -Force
        Good "Your original game saved as avalanche-game.original.exe (the uninstaller puts it back)."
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
    Copy-Unblocked (Join-Path $Here "mods\$Name") $dst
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

# -------------------------------------------------------------------------------- the menu background's files ----
$Backgrounds = Join-Path $AppData "MenuBackground"

function Remove-Backgrounds {
    if (-not (Test-Path -LiteralPath $Backgrounds)) { return }
    if (Ask-YesNo "Also delete your saved backgrounds ($Backgrounds)? Your original files are kept either way.") {
        Remove-Item -LiteralPath $Backgrounds -Recurse -Force
        Good "Saved backgrounds deleted."
    } else {
        Say "   Your saved backgrounds are kept (they're back if you install the mod again)."
    }
}

# ------------------------------------------------------------------------------------ the music player tool ----
$MusicTool = Join-Path ([Environment]::GetFolderPath("MyDocuments")) "Custom Music Player for Project Avalanche"
$Shortcut = Join-Path ([Environment]::GetFolderPath("Desktop")) "Update Custom Music.lnk"

function Refresh-Path {
    $env:Path = [Environment]::GetEnvironmentVariable("Path", "Machine") + ";" + [Environment]::GetEnvironmentVariable("Path", "User")
}

# Every way Python 3 may be installed: the py launcher, python / python3 on the PATH (the Microsoft Store's too: its
# python.exe answers only once Python is really installed from the Store), the registry's list of Python installs
# (python.org's, Anaconda's and others', even without PATH), and the usual folders.
function Python-Candidates {
    $cands = New-Object System.Collections.ArrayList
    $add = { param($c) if ($c -and $c[0] -and -not ($cands | Where-Object { $_[0] -eq $c[0] -and $_.Count -eq $c.Count })) { [void]$cands.Add($c) } }
    $py = Get-Command "py" -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($py) { & $add @($py.Source, "-3") }
    foreach ($name in @("python", "python3")) {
        Get-Command $name -All -CommandType Application -ErrorAction SilentlyContinue | ForEach-Object { & $add @($_.Source) }
    }
    foreach ($root in @("HKCU:\Software\Python", "HKLM:\Software\Python", "HKLM:\Software\WOW6432Node\Python")) {
        Get-ChildItem -Path $root -ErrorAction SilentlyContinue | ForEach-Object {
            Get-ChildItem -Path $_.PSPath -ErrorAction SilentlyContinue | Where-Object { $_.PSChildName -like "3*" } | ForEach-Object {
                $ip = Get-ItemProperty -Path (Join-Path $_.PSPath "InstallPath") -ErrorAction SilentlyContinue
                if ($ip) {
                    if ($ip.ExecutablePath) { & $add @($ip.ExecutablePath) }
                    if ($ip.'(default)') { & $add @((Join-Path $ip.'(default)' "python.exe")) }
                }
            }
        }
    }
    $globs = @(
        "$env:LOCALAPPDATA\Programs\Python\Python3*\python.exe",
        "$env:ProgramFiles\Python3*\python.exe",
        "${env:ProgramFiles(x86)}\Python3*\python.exe",
        "$env:SystemDrive\Python3*\python.exe",
        "$env:USERPROFILE\anaconda3\python.exe",
        "$env:USERPROFILE\miniconda3\python.exe",
        "$env:LOCALAPPDATA\anaconda3\python.exe",
        "$env:LOCALAPPDATA\miniconda3\python.exe",
        "$env:ProgramData\anaconda3\python.exe",
        "$env:ProgramData\miniconda3\python.exe",
        "$env:USERPROFILE\scoop\apps\python\current\python.exe",
        "$env:LOCALAPPDATA\Microsoft\WindowsApps\python3.exe",
        "$env:LOCALAPPDATA\Microsoft\WindowsApps\python.exe"
    )
    foreach ($g in $globs) {
        Get-ChildItem -Path $g -ErrorAction SilentlyContinue | Sort-Object FullName -Descending | ForEach-Object { & $add @($_.FullName) }
    }
    return , $cands
}

# Whether a Python command runs and is Python 3 (its answer read whatever else it prints, its errors ignored).
function Test-Python($c) {
    $exe = $c[0]
    $rest = @($c | Select-Object -Skip 1)
    $old = $ErrorActionPreference
    $ErrorActionPreference = "SilentlyContinue"
    try {
        $out = & $exe @rest -c "import sys; print('PYVER=%d' % sys.version_info[0])" 2>$null
        return ($LASTEXITCODE -eq 0 -and (@($out) -contains "PYVER=3"))
    } catch {
        return $false
    } finally {
        $ErrorActionPreference = $old
    }
}

function Find-Python {
    foreach ($c in (Python-Candidates)) {
        if (Test-Python $c) { return , $c }
    }
    return $null
}

function Has-Winget { return [bool](Get-Command "winget" -ErrorAction SilentlyContinue) }

function Ensure-Python {
    Step "Checking for Python 3 (the song updater runs on it)"
    $py = Find-Python
    if ($py) { Good "Python found: $($py -join ' ')"; return , $py }
    Warn "Python 3 wasn't found in the usual places."
    $tried = @(Python-Candidates | ForEach-Object { $_[0] })
    if ($tried.Count -gt 0) { Say ("   Tried (none answered as Python 3): " + ($tried -join "; ")) }
    while ($true) {
        Say "   If Python 3 is installed somewhere else, paste the full path to its python.exe here"
        Say "   (for example C:\Python312\python.exe), or just press Enter to skip:"
        $path = (Read-Host "   python.exe").Trim().Trim('"')
        if (-not $path) { break }
        if (Test-Path -LiteralPath $path -PathType Container) { $path = Join-Path $path "python.exe" }
        if ((Test-Path -LiteralPath $path) -and (Test-Python @($path))) { Good "Python found: $path"; return , @($path) }
        Warn "That isn't a Python 3 python.exe: $path"
    }
    if ((Has-Winget) -and (Ask-YesNo "Install Python 3 now? (free, from python.org through Windows' winget; needs internet)")) {
        winget install -e --id Python.Python.3.12 --scope user --accept-package-agreements --accept-source-agreements
        Refresh-Path
        $py = Find-Python
        if ($py) { Good "Python installed."; return , $py }
    }
    Warn "Install Python 3 from https://www.python.org/downloads/ (tick 'Add python.exe to PATH'),"
    Warn "then run Windows\INSTALL.bat again."
    Start-Process "https://www.python.org/downloads/"
    Fail "Python 3 is needed for the Custom Music Player."
}

function Ensure-Ffmpeg([string]$Why = "needed only for M4A / AAC / WMA / Opus songs",
                       [string]$Without = "Without it, only OGG, FLAC, WAV and MP3 songs can be used.") {
    Step "Checking for ffmpeg ($Why)"
    $winget = Join-Path $env:LOCALAPPDATA "Microsoft\WinGet\Links\ffmpeg.exe"
    if ((Get-Command "ffmpeg" -ErrorAction SilentlyContinue) -or (Test-Path -LiteralPath $winget)) { Good "ffmpeg found."; return }
    Say "   ffmpeg isn't installed. $Without"
    if ((Has-Winget) -and (Ask-YesNo "Install ffmpeg now? (free, through Windows' winget; needs internet)")) {
        winget install -e --id Gyan.FFmpeg --accept-package-agreements --accept-source-agreements
        Refresh-Path
        if (Get-Command "ffmpeg" -ErrorAction SilentlyContinue) { Good "ffmpeg installed." }
        else { Warn "ffmpeg was installed; it works after you restart your PC (or sign out and in)." }
    } else {
        Say "   Skipped. You can install it later: winget install ffmpeg"
    }
}

function Install-MusicTool {
    Step "Installing the song updater in $MusicTool"
    New-Item -ItemType Directory -Path $MusicTool -Force | Out-Null
    $src = Join-Path $Here "music-tool"
    foreach ($item in Get-ChildItem -LiteralPath $src) {
        $to = Join-Path $MusicTool $item.Name
        if ($item.Name -eq "settings.txt" -and (Test-Path -LiteralPath $to)) {
            Good "Kept your settings.txt."
            continue
        }
        Copy-Unblocked $item.FullName $MusicTool
    }
    Good "Song updater installed."
    Choose-SongsFolder
    $ws = New-Object -ComObject WScript.Shell
    $lnk = $ws.CreateShortcut($Shortcut)
    $lnk.TargetPath = Join-Path $MusicTool "Update Custom Music.bat"
    $lnk.WorkingDirectory = $MusicTool
    $lnk.Description = "Puts the songs from your Custom Music folder into Project Avalanche"
    $lnk.Save()
    Good "Desktop shortcut made: 'Update Custom Music'."
}

# The songs folder (settings.txt's songs_folder: Music\SSX Custom Music by default), made for you, with a desktop
# shortcut to it.
function Choose-SongsFolder {
    $settings = Join-Path $MusicTool "settings.txt"
    $text = [IO.File]::ReadAllText($settings)
    $m = [regex]::Match($text, '(?m)^[ \t]*songs_folder[ \t]*=[ \t]*([^\r\n]*?)[ \t]*(?=\r?$)')
    $current = if ($m.Success) { [Environment]::ExpandEnvironmentVariables($m.Groups[1].Value) } else { "" }
    if (-not $current) { $current = Join-Path ([Environment]::GetFolderPath("MyMusic")) "SSX Custom Music" }
    Step "Your songs folder"
    New-Item -ItemType Directory -Path $current -Force | Out-Null
    Good "Songs folder: $current"
    $ws = New-Object -ComObject WScript.Shell
    $lnk = $ws.CreateShortcut((Join-Path ([Environment]::GetFolderPath("Desktop")) "SSX Custom Music.lnk"))
    $lnk.TargetPath = $current
    $lnk.Description = "Your songs for Project Avalanche: put songs here, then run Update Custom Music"
    $lnk.Save()
    Good "Desktop shortcut made: 'SSX Custom Music' (your songs folder)."
}

function Run-MusicUpdate($py) {
    Step "Running Update Custom Music for the first time (installs the mod and your songs)"
    Wait-GameClosed
    # (remembered for 'Update Custom Music': the Python this installer found)
    $line = (@($py) | ForEach-Object { '"' + $_ + '"' }) -join " "
    [IO.File]::WriteAllText((Join-Path $MusicTool "python-command.txt"), $line + "`r`n", $Utf8)
    $exe = $py[0]
    $rest = @($py | Select-Object -Skip 1) + @((Join-Path $MusicTool "update_custom_music.py"))
    Push-Location $MusicTool
    try { & $exe @rest } finally { Pop-Location }
}

# ------------------------------------------------------------------------------------------------- the run ----
try {
    Say ""
    Say "  ============================================================" "Cyan"
    Say ("   {0} {1} - by Hydropwnix" -f $Title, $(if ($Mode -eq "install") { "installer" } else { "uninstaller" })) "White"
    Say "  ============================================================" "Cyan"

    if ($Mode -eq "install") {
        switch ($Package) {
            "ui" {
                Install-GameUpdate
            }
            "cheatmenu" {
                Install-GameUpdate
                Install-Mod "avalanche-menu"
            }
            "skipintros" {
                Install-GameUpdate
                Install-Mod "skip-intros"
            }
            "eventmenus" {
                Install-GameUpdate
                # (the test versions' folders, 3D Rider Select and Rider Portraits HD: this mod has them both)
                foreach ($oldName in @("custom-rider-select", "rider-portraits")) {
                    $old = Join-Path $ModsDir $oldName
                    if (Test-Path -LiteralPath $old) {
                        Remove-Item -LiteralPath $old -Recurse -Force
                        Unregister-Mod $oldName
                        Good "Removed the older $oldName mod (Custom Event Menus includes it)."
                    }
                }
                Install-Mod "custom-event-menus"
            }
            "hiddenmaps" {
                Install-GameUpdate
                Install-Mod "hidden-maps"
            }
            "enhancedmenus" {
                Install-GameUpdate
                Require-GameData
                # (the mods it's made of, installed on their own before: it has them all, so they're taken out)
                foreach ($oldName in $InEnhancedMenus) {
                    $old = Join-Path $ModsDir $oldName
                    if (Test-Path -LiteralPath $old) {
                        Wait-GameClosed
                        Remove-Item -LiteralPath $old -Recurse -Force
                        Unregister-Mod $oldName
                        Good "Removed the separate $oldName mod (Enhanced Menus includes it)."
                    }
                }
                Install-Mod "enhanced-menus"
            }
            "background" {
                Install-GameUpdate
                Install-Mod "custom-menu-background"
                Ensure-Ffmpeg "needed only for videos that aren't AV1 WEBM already" "Without it, pictures and AV1 WEBM videos still work; other videos can't be converted."
            }
            "music" {
                Require-GameData
                Install-GameUpdate
                $py = Ensure-Python
                Ensure-Ffmpeg
                Install-MusicTool
                Run-MusicUpdate $py
            }
        }
        Say ""
        Say "  ============================================================" "Green"
        Say "   Done! $Title is installed." "Green"
        switch ($Package) {
            "ui"         { Say "   Start Project Avalanche as usual: the fixes are in." "Green" }
            "cheatmenu"  { Say "   Start Project Avalanche and press F1 (or click the left stick) to open the menu." "Green" }
            "background" { Say "   Start Project Avalanche and press F3 on the main menu to pick your background." "Green" }
            "skipintros" { Say "   Start Project Avalanche: it opens straight at the main menu." "Green" }
            "eventmenus" { Say "   Start Project Avalanche and pick an event: the character select shows your riders in 3D." "Green" }
            "hiddenmaps" { Say "   Start Project Avalanche: Explore -> Rockies -> Test Peak (between Mount Robson and Extinguisher Tower)." "Green" }
            "enhancedmenus" {
                Say "   Start Project Avalanche: it opens straight at the main menu. Pick an event to see your riders" "Green"
                Say "   in 3D, and look for the Test Peak in Explore -> Rockies." "Green"
            }
            "music"      {
                Say "   1. Put your songs in your songs folder: the 'SSX Custom Music' shortcut on your" "Green"
                Say "      desktop opens it." "Green"
                Say "   2. Double-click 'Update Custom Music' on your desktop." "Green"
                Say "   3. Start Project Avalanche and press F2 (or click the right stick)." "Green"
            }
        }
        Say "  ============================================================" "Green"
    } else {
        switch ($Package) {
            "ui" {
                Step "Putting back the original game"
                $others = Installed-Mods
                if ($others.Count -gt 0) {
                    Warn ("These mods are installed and need the game update: " + ($others -join ", ") + ".")
                    Warn "Putting back the original game makes them stop working until you install one of them again."
                    if (Ask-YesNo "Put back the original game anyway?") { Restore-Game } else { Say "   The game update stays." }
                } elseif (Ask-YesNo "Put back the original game (your game without Hydropwnix's fixes)?") {
                    Restore-Game
                } else {
                    Say "   The game update stays."
                }
            }
            "cheatmenu" { Uninstall-Mod "avalanche-menu" }
            "skipintros" { Uninstall-Mod "skip-intros" }
            "eventmenus" { Uninstall-Mod "custom-event-menus" }
            "hiddenmaps" { Uninstall-Mod "hidden-maps" }
            "enhancedmenus" {
                Uninstall-Mod "enhanced-menus"
                # (it has Clean UI & Fixes too: the original game offered back, as that package's uninstaller does)
                Step "Putting back the original game"
                $others = Installed-Mods
                if ($others.Count -gt 0) {
                    Warn ("These mods are still installed and need the game update: " + ($others -join ", ") + ".")
                    Warn "Putting back the original game makes them stop working until you install one of them again."
                    if (Ask-YesNo "Put back the original game anyway?") { Restore-Game } else { Say "   The game update stays." }
                } elseif (Ask-YesNo "Put back the original game (your game without Clean UI & Fixes)?") {
                    Restore-Game
                } else {
                    Say "   The game update stays."
                }
            }
            "background" {
                Uninstall-Mod "custom-menu-background"
                Remove-Backgrounds
            }
            "music" {
                Uninstall-Mod "custom-music"
                if (Test-Path -LiteralPath $Shortcut) { Remove-Item -LiteralPath $Shortcut -Force }
                $songsLnk = Join-Path ([Environment]::GetFolderPath("Desktop")) "SSX Custom Music.lnk"
                if (Test-Path -LiteralPath $songsLnk) { Remove-Item -LiteralPath $songsLnk -Force }
                if ((Test-Path -LiteralPath $MusicTool) -and (Ask-YesNo "Also delete the song updater folder ($MusicTool)? Your songs folder is kept either way.")) {
                    Remove-Item -LiteralPath $MusicTool -Recurse -Force
                    Good "Song updater folder deleted."
                }
            }
        }
        if ($Package -ne "ui" -and $Package -ne "enhancedmenus") {
            Say ""
            Say "   The game update (Hydropwnix's fixes) stays installed: other mods may need it."
            Say "   To put back the original game, run UNINSTALL.bat (in the Windows folder) from the Clean UI & Fixes package,"
            Say "   or rename avalanche-game.original.exe back to avalanche-game.exe in your game folder."
        }
        Say ""
        Say "   Done: $Title is uninstalled." "Green"
    }
} catch {
    if ("$_" -ne "stopped") {
        Write-Host ""
        Write-Host "   X   Something went wrong: $_" -ForegroundColor Red
        Write-Host "       Nothing else was changed. See TROUBLESHOOTING in README.txt." -ForegroundColor Red
    }
    exit 1
}
