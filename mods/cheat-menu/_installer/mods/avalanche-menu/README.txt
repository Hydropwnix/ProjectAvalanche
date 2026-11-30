====================================================================================================
   CHEAT MENU   v1.6.0   for Project Avalanche v0.4.2 (SSX 2012 on PC)
   by Hydropwnix
====================================================================================================

An in-game cheat menu for single player. Press F1 (or click the left stick) to open it.


1. FEATURES
----------------------------------------------------------------------------------------------------
  - Infinite credits: your bank never goes down. Credits you earn meanwhile are kept for when you turn it off.
  - Unlimited rewind: rewind as often as you like, as far back as the start of the run (hold the rewind for a
    couple of seconds and it speeds up, to 6 times the game's speed at most). Up to 30 minutes of a run is kept.
  - Keep mods after a run: the mods you equip stay equipped and in your inventory after the run.
  - Unlimited gear: wingsuit, ice axe, armour, head lamp, pulse goggles and oxygen never run out.
  - Rider levels: set any rider (or all of them) to any level from 1 to 15. Riders are listed in the
    character select's order, with retro riders named "Retro Eddie", "Retro Mac" and so on.
  - Works with keyboard, gamepad and mouse, fits any screen size, and shares its keys with the Custom Music
    Player (F2) and Custom Menu Background (F3): opening one closes the others.


2. CONTROLS
----------------------------------------------------------------------------------------------------
                          KEYBOARD          GAMEPAD                       MOUSE
  Open / close            F1                L3 (click the left stick)     -
  Move                    Up / Down         D-pad or left stick           point
  Change a value          Left / Right      D-pad or left stick           click the arrows
  Select / switch         Enter             A                             left click
  Back                    Backspace         B                             right click
  Type a level            0 - 9             -                             -

  Hold up or down to keep scrolling. On a gamepad the menu opens in the menus, or in a run while paused.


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
    Then press F1 in the game.


4. SETTINGS
----------------------------------------------------------------------------------------------------
  Edit  %LOCALAPPDATA%\Project Avalanche\Mods\avalanche-menu\resource.toml  in Notepad, save, restart the game:
    menu_scale        the menu's size (0.3 to 1.5)
    target_level      the highest level the level editor sets
    set_credits       sets your credits to this number, once (again whenever you change it)
    [settings.keys]   the key bindings


5. ABOUT THE GAME UPDATE
----------------------------------------------------------------------------------------------------
  The Cheat Menu needs a few changes to the game itself (its mod support, unlimited rewind, keeping mods after a
  run), so this package includes an updated Project Avalanche v0.4.2. Every Hydropwnix package carries the same
  update, so the mods work alone or together, installed in any order.
    - Your original game is kept as avalanche-game.original.exe.
    - Your save, settings and game files are never touched.
    - A newer update installed by another package is never replaced by an older one.


6. UNINSTALL
----------------------------------------------------------------------------------------------------
  Double-click  Windows\UNINSTALL.bat  (Linux:  ./Linux/UNINSTALL.sh ). This removes the mod; the game update
  stays for the other mods. To put back the original game too, uninstall the Enhanced Menus package.
  Or just switch it off for now: in the Project Avalanche launcher, Mods -> "Cheat Menu".


7. TROUBLESHOOTING
----------------------------------------------------------------------------------------------------
  - F1 does nothing: check the mod is switched on in the launcher's Mods page.
  - The menu can't change anything: run the installer again and pick the folder you play from.
  - It never opens in multiplayer, by design.


8. CREDITS
----------------------------------------------------------------------------------------------------
  Project Avalanche: https://github.com/MnkyArts/ProjectAvalanche (MIT licence; its licence and third-party
  notices are in _installer\game-update).  Mod by Hydropwnix.
  Controller button icons: Button Icons and Controls by Zacksly (CC BY 3.0 Licensed | zacksly.itch.io),
  modified: cut from the pack's sheets and resized, the D-pad's two-way pictures made from its one-way ones.


9. CHANGES
----------------------------------------------------------------------------------------------------
  v1.6.0  The game's save keeps your real credits while infinite credits is on (with the game update), and
          set_credits in resource.toml sets them. Holding rewind speeds up to 6 times at most. Key hints drawn as
          the game's button and key pictures, in one row; square switches; the menus' sounds (game update).
  v1.5.0  Unlimited rewind and Keep mods after a run (both need the game update in this package). The
          Legendary-only shop switch is gone (the shops sell every rarity again).
  v1.4.0  For Project Avalanche v0.4.2. The menus' corner panel always in the window's bottom right corner.
  v1.3.1  Space selects as well as Enter.
  v1.3.0  For Project Avalanche v0.4.1, now also the Linux version of the game.
          Riders listed in the character select's order with proper names
          (Retro Eddie...). Hold up or down to keep scrolling. A rider set to a lower level can buy the levels
          above it again.
  v1.2.0  For v0.4.0.
  v1.1.0  For v0.3.2.
