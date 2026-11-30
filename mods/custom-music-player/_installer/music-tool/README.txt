====================================================================================================
   CUSTOM MUSIC PLAYER   v2.7.0   for Project Avalanche v0.4.2 (SSX 2012 on PC)
   by Hydropwnix
====================================================================================================

Your own songs in the game, with an in-game music player. Press F2 (or click the right stick).


1. FEATURES
----------------------------------------------------------------------------------------------------
  - Your songs play in rides and, if you like, in the menus: mixed with the game's soundtrack or on their own.
  - Up to 4 GB of music. OGG, FLAC, WAV, MP3, M4A, AAC, WMA and Opus. OGG, FLAC, WAV and MP3 play as they are, at
    their full quality (with the game's effects in a run, as any song).
  - The player: previous / play-pause / next, a time bar, volume, shuffle and repeat, favourites.
  - Playlists, including RACE IT!, TRICK IT! and SURVIVE IT! that play during those runs.
  - Search, edit and reorder your songs; restore songs you removed.
  - Songs you add to your songs folder, remove from it or rename show up in the player by themselves while you play
    (Windows).
  - A "Now playing" card when a new song starts.
  - Song names in any language.


2. CONTROLS
----------------------------------------------------------------------------------------------------
                          KEYBOARD          GAMEPAD                       MOUSE
  Open / close            F2                R3 (click the right stick)    -
  Move                    arrows            D-pad or left stick           point
  Select                  Enter             A                             left click
  Back                    Backspace         B                             right click
  Song options            \                 Y                             right click on a song
  Change tab              [  /  ]           LB / RB                       click a tab
  Song list               Left (out) / Right (back)                        click the tab


3. INSTALL
----------------------------------------------------------------------------------------------------
  WINDOWS
    1. Close Project Avalanche.
    2. Unzip this download, open its Windows folder and double-click  INSTALL.bat
       (if Windows says "Windows protected your PC": More info -> Run anyway).
    3. The installer finds your game by itself (or asks you to pick the folder with "Project Avalanche.exe").
    4. Wait for "Done!" and start the game.
    Running it again is always safe.

  LINUX (the Windows version of Project Avalanche through Wine or Proton)
    1. Close the game and unzip this download.
    2. In a terminal in the extracted folder, run:  ./Linux/INSTALL.sh   (or:  bash Linux/INSTALL.sh)
    3. The installer finds your game (or asks for the folder with avalanche-game.exe in it).
    The installer offers to install Python 3 and ffmpeg if they're missing (say Y), and puts two shortcuts on
    your desktop: "SSX Custom Music" (your songs folder) and "Update Custom Music".
    On Linux, install them from your distribution first, e.g.  sudo apt install python3 ffmpeg


4. ADDING SONGS
----------------------------------------------------------------------------------------------------
  1. Put songs in your songs folder (the "SSX Custom Music" shortcut). Subfolders are fine.
  2. That's it: while the game runs it watches the folder, and a few seconds later the songs are in the player (F2).
     Songs you delete from the folder leave it, and a renamed song keeps its favourite and its playlists.
  The first time after installing, or with the game closed, double-click "Update Custom Music" (or just start the
  game: it checks the folder as it starts). Name untagged files "Artist - Title.mp3".
  On Linux, run "Update Custom Music" and restart the game after changing your songs.


5. ABOUT THE GAME UPDATE
----------------------------------------------------------------------------------------------------
  This package includes a game update: Project Avalanche v0.4.2 with Hydropwnix's fixes and mod support. Every
  Hydropwnix package carries the same update, so the mods work alone or together, installed in any order.
    - Your original game is kept as avalanche-game.original.exe.
    - Your save, settings and game files are never touched.
    - A newer update installed by another package is never replaced by an older one.


6. UNINSTALL
----------------------------------------------------------------------------------------------------
  Double-click  Windows\UNINSTALL.bat  (Linux:  ./Linux/UNINSTALL.sh ). This removes the mod; the game update
  stays for the other mods. To put back the original game too, uninstall the Enhanced Menus package.
  Or just switch it off for now: in the Project Avalanche launcher, Mods -> "Custom Music Player".
  Your songs folder and your playlists are kept.


7. CREDITS
----------------------------------------------------------------------------------------------------
  Project Avalanche: https://github.com/MnkyArts/ProjectAvalanche (MIT licence; its licence and third-party
  notices are in _installer\game-update).  Mod by Hydropwnix.
  Controller button icons: Button Icons and Controls by Zacksly (CC BY 3.0 Licensed | zacksly.itch.io),
  modified: cut from the pack's sheets and resized, the D-pad's two-way pictures made from its one-way ones.


8. CHANGES
----------------------------------------------------------------------------------------------------
  v2.7.0  Continuous carries the song between the menus and a run with no join heard (the game picks it up at the
          very place it plays: with the game update). A song no longer ends early when the run's pause menu was
          open. Key hints drawn as the game's button and key pictures (LB / RB, [ ], \ and Del too); square switches;
          the menus' select, move and back sounds (game update). R3 opens the player as it's let go, so both sticks
          together (L3 + R3) can open the Custom Menu Background.
  v2.6.0  MP3s play in the game as they are, at their own quality (they were converted to OGG, losing a little):
          the game decodes MP3 itself now, the game's effects in a run applied as to any song.
          Favorites is a playlist of its own (its tab beside Songs, while you have a favorite), not the top of the
          songs list. New setting Continuous (under Sort songs): the song playing keeps playing through the menus and
          runs; it and Event playlists switch each other off. The game's songs can't be deleted from the songs list
          (Game soundtrack switches them on and off), only taken out of a playlist.
          A better shuffle: every song of the list (or playlist) plays once before any plays again, and the songs
          you heard lately (even last session) wait till the end of the next round.
  v2.5.0  The game follows your songs folder while it runs: added, removed and renamed songs come in by themselves,
          and a renamed song keeps its favourite, playlists and on/off switch. Removing or putting back a song in the
          player takes effect in the game too, without Update Custom Music or a restart.
  v2.4.0  For Project Avalanche v0.4.2. The menus' corner panel always in the window's bottom right corner.
  v2.3.2  Space selects as well as Enter (Enter still finishes typing). The game update's latest fixes.
  v2.3.1  For Project Avalanche v0.4.1, now also the Linux version of the game.
  v2.3.0  For v0.4.0.
