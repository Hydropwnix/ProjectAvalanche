====================================================================================================
   CHEAT MENU   v2.1.0   for Project Avalanche v0.4.3 (SSX 2012 on PC)
   by Hydropwnix
====================================================================================================

Single-player cheats: credits, rewinds, mods, gear, the store and rider levels.

With the Enhanced Menus v2 game update it is the drawn cheat menu window of v1.x again: F1 or the
left stick's click (L3) opens it. Without the update it is a page of the game's own Options -> Mods.


INSTALL
----------------------------------------------------------------------------------------------------
  Launcher -> Content -> Mods -> add this folder (or its .zip). The game asks you to allow its powers
  the first time: it changes your profile (credits, rider levels) and the game's rules in single
  player (your runs are marked as modded).

  For the drawn window, install the Enhanced Menus v2 game update too (its own README).

  Had an older version? Its folder was called "avalanche-menu": remove it in Content -> Mods first.


OPENING IT
----------------------------------------------------------------------------------------------------
  With Enhanced Menus v2:
    F1 on the keyboard, or the left stick's click (L3) on a gamepad, in the menus. In a run the
    keyboard opens it any time; the gamepad opens it when the run is paused (so a stray click
    can't pop it up mid-ride). It doesn't open online.
    Arrows (or the D-pad) move and change, Enter (A) selects, Backspace (B) goes back. The mouse
    works too. F1 / L3 closes it.

  Without it:
    Options -> Mods -> Cheat Menu, or Mods in the pause menu during a run.


WHAT'S IN IT
----------------------------------------------------------------------------------------------------
  CREDITS        Set your bank (up to 999,979,999). Infinite Credits: buying never takes credits.
  RUNS           Unlimited Rewind; Rewind Length from 15 s to 10 min; Rewind Speed x1 to x10;
                 Keep Mods (after a run); Unlimited Gear (wingsuit, ice axe, armour, head lamp,
                 pulse goggles, oxygen).
  STORE          Rarity: the stores' lowest rarity (Any, Uncommon+, Rare+, Epic+, Legendary).
  RIDER LEVELS   One rider or All Riders, level 1 to 15.

  The switches are remembered (the window and the Options page share them) and put back every
  time the game starts. Credits and levels change in the menus only, not during a run or online;
  the game turns the switches off online and the mod puts them back when you leave.

  The game reads your profile for a few seconds after it starts: until then the window says
  "Reading your profile...".

  With the Enhanced Menus v2 game update, Infinite Credits shows the infinity sign and lets you buy
  anything, and a rider's level can be set lower as well as higher.


SETTINGS (resource.toml)
----------------------------------------------------------------------------------------------------
  menu_scale     The window's size: 0.7 is 70% of the game's full-size screens (0.3 to 1.5).
  [settings.keys] (optional) Your own keys, as v1.x had them: toggle, up, down, decrease, increase,
                 select, back. Leave it out for F1 / L3 and the arrows.


CREDITS
----------------------------------------------------------------------------------------------------
  Controller button icons: Button Icons and Controls by Zacksly (CC BY 3.0 Licensed | zacksly.itch.io),
  modified: cut from the pack's sheets and resized.

CHANGES
----------------------------------------------------------------------------------------------------
  v2.1.0  The drawn window of v1.x is back (F1 / L3, with Enhanced Menus v2), with every setting of
          v2.0's page. Without the update, the Options -> Mods page as in v2.0. The package is
          now named "cheat-menu" (it was "avalanche-menu"). Every setting's name in title case;
          Keep Mods; Rarity, with shorter names; Rewind Speed in whole steps, x1 to x10; the riders
          in the character select's order, the retro riders as "Retro ..."; the switches glow and
          pulse like the music player's; the number boxes fit their numbers. With the game update,
          Infinite Credits show the infinity sign and let you buy anything, and levels can be
          lowered as well as raised.
  v2.0.0  A native menu page for v0.4.3; levels stop at 15 (the game's limit for scripts) and
          unlimited gear is one switch for all gear.
