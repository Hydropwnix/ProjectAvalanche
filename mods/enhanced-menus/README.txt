====================================================================================================
   ENHANCED MENUS   v3.0.0   for Project Avalanche v0.4.3 (SSX 2012 on PC)
   by Hydropwnix
====================================================================================================

Clean UI & Fixes, Skip Intros, Custom Event Menus, Hidden Maps, HD Icons, the Cheat Menu, the Custom
Music Player and Custom Menu Background in one mod: cleaner menus with mouse and keyboard everywhere,
the game starts straight at the main menu, your riders stand in 3D in reworked character select and
equipment menus with a shop, sharp icons are made from the game's own 3D models, the developers' unused
Test Peak is in the Rockies, a cheat menu (F1), a music player for your own songs (F2), and your own
picture or video behind the globe.

There is no installer: you copy two things by hand (see 3).

  Game Update\avalanche-game.exe   Project Avalanche v0.4.3 with the Enhanced Menus changes built in.
  Mod\enhanced-menus\              The mod: its pictures, the cheat menu, the music player, the menu
                                   background, and the switch that turns the menus on.


1. FEATURES
----------------------------------------------------------------------------------------------------
  CLEANER MENUS AND FIXES (Clean UI & Fixes: always on with the game update)
    - Mouse and keyboard on the range globe, peaks, drops, pop-ups and the pause menu (hover, click, drag
      the globe; Enter / Space to choose, Backspace to go back, X for Freeride).
    - Pop-ups in a neat box in the middle; Back on the main menu asks whether to quit.
    - A tidier main menu, without the unfinished RiderNet and Global Events entries or Video Calibration.
    - The globe opens on the range, peak and drop you last looked at.
    - Shop offers lean toward what your event rewards; gear keeps scaling for riders past level 10.

  STARTING THE GAME (Skip Intros)
    - No EA logo, ESRB screen, "press start" screen or autosave notice: a fade from black into the main
      menu with its music. A damaged save still stops and asks what to do.

  CHARACTER SELECT (Custom Event Menus)
    - The highlighted rider stands in 3D in their card, wearing their suit and gear.
    - The list runs across the whole screen and goes round; retro riders get a suit and board of their own.
    - Buy levels 11 to 15: "(X) Purchase" and its price show beside the highlighted card.
    - Sharper portraits in every suit; opens on the rider you played last.

  EQUIPMENT MENU (Custom Event Menus)
    - Your rider in 3D beside the options: turn, move and zoom them; hover an item and they wear it.
    - Favourites: a gold star, and the item goes to the top of its list.
    - A loadout remembered for each kind of event (Trick It, Race It, Survive It...), for every rider.
    - Sell items you don't want ((X) Sell, then (X) Confirm Sell).

  THE SHOP (Custom Event Menus)
    - The coin-stack button beside Suit and Board: buy suits, boards, gear and mods, by rarity.
    - Boards: pick their type and perk, and give them a glowing edge in any colour and strength.
    - Your own boards: the "+" tile asks for a PNG (start from _template_blank.png in
      %LOCALAPPDATA%\Project Avalanche\CustomBoards). The new board opens ready to set up and buy.
      (RB) Delete, twice, sends one of your boards' pictures to the Recycle Bin.

  ICONS (HD Icons)
    - Every suit, board and piece of gear photographed from its 3D model (glowing suits glowing), clean new
      icons for the mods and geotags, and a sharper portrait for Travis. The retro riders get v1.1's
      portraits back (the game update shows them in place of the DLC's own).
    - Each icon is made the first time it's seen and kept, so a list's first look can take a moment.

  FOR YOUR OTHER MODS
    - Mods' own menus get the arrows, Enter, Backspace, Delete, the letters, the mouse and the gamepad's
      buttons, and can hold them while open so the game's menu behind doesn't move (the Custom Music
      Player's F2 / R3 player in the menus and on the pause screen uses this).
    - Videos picked for a mod (Custom Menu Background) can be MP4, MOV, MKV, AVI, WMV and others, not
      just WebM: the game converts them with ffmpeg, if it's installed (PowerShell: winget install
      ffmpeg). The first two minutes are kept, at most 1920 x 1080 and 60 fps, without sound. Your
      original file is never changed.
    - Pictures picked for a mod that are larger than the game takes (over 4096 on a side, a 5120 x 1440
      ultrawide wallpaper, say) are scaled down to fit, keeping their shape, instead of being refused.
    - F1 reaches mods' own menus (the Cheat Menu's F1 / L3 window); a movie playing still takes it as
      its skip.

  YOUR OWN MUSIC
    - Songs played by a mod (the Custom Music Player) no longer get quieter on every bass hit: the
      game's music compressor levels them slowly instead of pumping with the beat. The game's own songs
      sound as before.

  SETTINGS (Options -> Mods -> Enhanced Menus)
    - Custom Menu Background: the background's own page (below).
    - Settings: Cheat Menu and Music Menu, both on at first. Switched off, F1 / F2 do nothing (the cheat
      menu's switches go back to the game's own, the music player's song stops and the game's music
      plays); switched on again, they're back as you left them. No restart needed.
    - Controls: the music player's play / pause, next and previous (suggested F6, F8, F7).
    - Y on the Mods list gives the Enhanced Menus page a key of its own (like the old F3).

  CHEAT MENU (F1 or L3)
    - Credits: set your bank (up to 999,979,999); Infinite Credits (the bank shows the infinity sign
      and buying never takes credits).
    - Runs: Unlimited Rewind; Rewind Length from 15 s to 10 min; Rewind Speed x1 to x10; Keep Mods
      after a run; Unlimited Gear (wingsuit, ice axe, armour, head lamp, pulse goggles, oxygen).
    - Store: the stores' lowest rarity (Any, Uncommon+, Rare+, Epic+, Legendary).
    - Rider levels: one rider or all of them, level 1 to 15, up or down.
    - Single player only. The switches are remembered and put back every time the game starts; credits
      and levels change in the menus only (not during a run). Your runs are marked as modded.

  MUSIC PLAYER (F2 or R3)
    - Your own songs (MP3, M4A, OGG, FLAC, WAV) and the game's 36, in the menus and on the mountain,
      playing instead of the game's music: previous / play-pause / next, a time bar, volume, shuffle and
      repeat, favourites, your playlists, search, and the RACE IT! / TRICK IT! / SURVIVE IT! playlists
      that play in their runs. A Now Playing card shows each new song.
    - Songs: "Add songs..." in the player, or "Open songs folder" and drop files in
      (%LOCALAPPDATA%\Project Avalanche\ModFiles\enhanced-menus\audio). Files dropped in by hand are
      named in lower case, letters, digits, _ and - only: blood_cultures_-_moon.mp3 shows as "Moon" by
      "Blood Cultures". The list updates within a few seconds.

  CUSTOM MENU BACKGROUND (Options -> Mods -> Enhanced Menus -> Custom Menu Background)
    - Choose a Picture... (PNG, JPG) or Choose a Video... (WEBM; MP4, MOV, MKV, AVI, WMV and others with
      ffmpeg, see above): it fills the screen behind the globe, a video looping without sound.
    - Pause Video holds a video on its frame; Default Background brings the original back; Saved
      Backgrounds keeps everything you've picked, to use again or delete. Your choice is put back every
      time the game starts.

  TEST PEAK (Hidden Maps)
    - In Explore -> Rockies, between Mount Robson and Extinguisher Tower: the developers' test drops down
      a winding glowing path, all unlocked. Y on its drop screen switches every drop between Trick It and
      Race It.


2. CONTROLS
----------------------------------------------------------------------------------------------------
  CHARACTER SELECT        KEYBOARD          GAMEPAD                   MOUSE
  Move along the list     Left / Right      D-pad or left stick       scroll wheel, or click a card
  Choose the rider        Enter or Space    A                         click the highlighted card
  Buy the next level      X                 X                         click "(X) Purchase"
  Back                    Backspace         B                         right click

  EQUIPMENT MENU          KEYBOARD          GAMEPAD                   MOUSE
  Move / choose           arrows / Space    D-pad / A                 hover / left click
  Favourite an item       Y                 Y                         click the scroll wheel
  Sell an item            X (twice)         X (twice)                 click "(X) Sell"
  Delete your own board   Delete or E (x2)  RB (twice)                -
  Turn the rider          -                 right stick               drag the rider
  Move the rider          -                 LB + right stick          right-drag the rider
  Zoom                    -                 triggers                  scroll over the rider
  Back                    Backspace         B                         right click

  TEST PEAK'S DROPS       Up / Down, Enter, X (Freeride), Y (Switch Event), Backspace

  CHEAT MENU              F1 (or L3) opens and closes it: in the menus, and in a run (the gamepad only
                          with the run paused). Arrows / D-pad move and change, Enter (A) selects,
                          Backspace (B) goes back; the mouse works too.
  MUSIC PLAYER            F2 (or R3) opens and closes it, in the menus and on the pause screen. Arrows /
                          D-pad move, Enter (A) presses, Backspace (B) goes back, \ (Y) a song's options,
                          [ and ] (LB / RB) the song list's tabs, Delete removes. Play / pause, next and
                          previous: F6, F8, F7 (Options -> Mods -> Enhanced Menus -> Controls).
  While either is open, the game's menu behind it doesn't see these keys.
  Hold a direction (or the left stick) to keep scrolling through any list.


3. INSTALL (by hand)
----------------------------------------------------------------------------------------------------
  You need Project Avalanche v0.4.3 already installed and working.

  A. Find your game folder: the folder with "Project Avalanche.exe" and "avalanche-game.exe" in it.
     (In the launcher, the folder it runs from. If you're not sure, search your PC for avalanche-game.exe.)

  B. Close Project Avalanche (the launcher and the game).

  C. Back up the original game: in the game folder, rename
         avalanche-game.exe   ->   avalanche-game.original.exe

  D. Copy  Game Update\avalanche-game.exe  from this download into the game folder.
     (If Windows asks, choose "Replace the file in the destination".)

  E. Add the mod: open the launcher, go to Content -> Mods, choose to add a mod, and pick this download's
     Mod\enhanced-menus folder. Make sure it's switched on.
     (By hand instead: copy the  enhanced-menus  folder into  %LOCALAPPDATA%\Project Avalanche\Mods
     and switch it on in the launcher's Mods list.)

  F. Start the game from the launcher.

  If you had v1.x installed: run its UNINSTALL.bat first (or do section 4 for it), then follow the steps
  above. If you had Skip Intros, Custom Event Menus, Hidden Maps or HD Icons on their own, remove them in
  Content -> Mods: Enhanced Menus has them all.

  Had the Cheat Menu, the Custom Music Player or Custom Menu Background (v2.x / v3.x) on their own?
  Remove them in Content -> Mods (they'd open twice otherwise). The first time Enhanced Menus v3 runs,
  it takes what they kept: your songs, playlists and favourites, the cheat switches, your saved
  backgrounds and the one in use. Their old data stays where it was until you delete it.

  Notes
    - The menu features come on only while the enhanced-menus mod is switched on. With it off, the updated
      game plays like plain v0.4.3 (Clean UI & Fixes stays, as it's in the game itself).
    - Your save, settings and game data are never touched.
    - If the launcher updates Project Avalanche or you use "Verify files", it puts its own
      avalanche-game.exe back. Copy this one in again (step D) if it's still for the same version.
    - Windows may say "Windows protected your PC" the first time: More info -> Run anyway.

  LINUX (the Windows version of Project Avalanche through Wine or Proton): the same steps, in the game
  folder inside your Wine / Proton prefix.


4. UNINSTALL (by hand)
----------------------------------------------------------------------------------------------------
  A. Close Project Avalanche (the launcher and the game).

  B. Put the original game back: in the game folder, delete  avalanche-game.exe , then rename
         avalanche-game.original.exe   ->   avalanche-game.exe
     (No backup? Use the launcher's "Verify files" instead: it downloads the original again.)

  C. Remove the mod: in the launcher, Content -> Mods, remove "Enhanced Menus"
     (or delete  %LOCALAPPDATA%\Project Avalanche\Mods\enhanced-menus ).

  Optional: the icons the game made are kept in  %LOCALAPPDATA%\Project Avalanche\GameData\BakedIcons
  and your own boards in  %LOCALAPPDATA%\Project Avalanche\CustomBoards. Delete them if you don't want
  them any more.

  To switch the menus off for a while without uninstalling, just switch the "Enhanced Menus" mod off in
  the launcher's Mods list.


5. CREDITS
----------------------------------------------------------------------------------------------------
  Project Avalanche: https://github.com/MnkyArts/ProjectAvalanche (MIT licence; its licence and
  third-party notices are in the Game Update folder). Mod by Hydropwnix.
  Controller button icons: Button Icons and Controls by Zacksly (CC BY 3.0 Licensed | zacksly.itch.io),
  modified: cut from the pack's sheets and resized, the D-pad's two-way pictures made from its one-way ones.


6. CHANGES
----------------------------------------------------------------------------------------------------
  v3.0.0  The Cheat Menu, the Custom Music Player and Custom Menu Background are part of the mod now:
          one install. Options -> Mods -> Enhanced Menus has the background's page, Settings to switch
          the Cheat Menu and the music player on and off (both on at first), and the player's Controls.
          The old mods' songs, playlists, favourites, cheats and backgrounds carry over by themselves.
          The music player's songs list shows the artist in its own column, under Song / Artist labels.
  v2.1.0  Mods' songs keep a steady level, no longer turned down when the bass gets heavy; oversized
          pictures picked for a mod are scaled down instead of refused; F1 reaches mods' own menus
          (the Cheat Menu's window). The retro riders' portraits are back; a custom menu background
          no longer has frost over it; infinite credits show the bank as the infinity sign and buy
          anything; rider levels can be lowered.
  v2.0.0  For Project Avalanche v0.4.3. No installer: the game update and the mod are copied by hand.
          The menus' music and background options moved out (Custom Music Player and Custom Menu
          Background do them on v0.4.3's own mod support). Mods' own menus get the menu keys and the
          gamepad (the Custom Music Player's F2 / R3 player is back); picked videos other than WebM
          are converted with ffmpeg. The shop button shows beside Suit and Board, and riders you
          don't own yet show their portrait in character select.
  v1.2.0  A new portrait for Travis, made from his 3-D model to match the others.
  v1.1.0  New portraits for the retro riders.
  v1.0.0  Clean UI & Fixes, Skip Intros, Custom Event Menus, Hidden Maps and HD Icons combined, for v0.4.2.
