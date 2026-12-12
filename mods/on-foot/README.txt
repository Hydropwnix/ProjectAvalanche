==========================================================================================
   ON-FOOT  v1.2.0  for Project Avalanche v0.4.3 (SSX 2012 on PC)  by Hydropwnix
==========================================================================================

Get off your board and walk. Stroll, run, sprint, climb, skid down on your boots, jump and
throw snowballs, anywhere on the mountain, then step back on your board and ride away.

  Windows\INSTALL.bat              Installs it all (Linux: Linux/INSTALL.sh)
  Game Update\avalanche-game.exe   Project Avalanche v0.4.3 with On-foot and Enhanced Menus
  Mod\on-foot\                     The mod (switches walking on)


CONTROLS
------------------------------------------------------------------------------------------
                     Gamepad                    Keyboard
  Off the board      D-pad down, stopped        B, stopped
  Back on it         D-pad down, any time       B, any time
  Walk / run         Left stick (a little /     W A S D (runs)
                     all the way)
  Sprint             Hold RT                    Hold Shift
  Jump               A                          Space
  Throw a snowball   B                          L
  Look around        Right stick                Numpad
  Rewind             LB                         Backspace


WHAT IT DOES
------------------------------------------------------------------------------------------
  Slopes     The rider leans into the hill going up, holds back going down, and steps
             across it sideways. Too steep to walk up: they sling the board on their back and
             climb on hands and feet. Sprinting downhill: they skid down on their boots.
  Board      Picked up off the snow and carried under the arm. Step back on at a run or in a
             skid and you keep the speed.
  Camera     Turns all the way round with the right stick, and stays where you put it until
             you have walked on for a moment.
  Snowballs  Burst in a puff of snow on whatever they hit. They don't hurt anybody.
  Jump       A plain jump. A high fall is taken in the knees, a higher one in a roll that
             carries the rider on, the board sliding along beside them.
  Riders     Men and women walk and stand in their own way.
  Where      Every single player ride: World Tour, Explore and Freeride. Not online.

  In the classic control scheme B is the rewind on the board. On foot B throws, and LB
  rewinds.


INSTALL
------------------------------------------------------------------------------------------
  Needs Project Avalanche v0.4.3, installed, with your game data set up. Unzip the download
  first, and close the game and the launcher.

  WINDOWS   Open the Windows folder and double-click INSTALL.bat. It finds your game (or asks
            for its folder), keeps the game you have now as avalanche-game.original.exe,
            installs the game update and switches the mod on. If Windows warns "Windows
            protected your PC": More info -> Run anyway.

  LINUX     The Windows version of the game through Wine or Proton. In the unzipped folder:
                bash Linux/INSTALL.sh

  BY HAND   1. In your game folder (where avalanche-game.exe is), rename avalanche-game.exe to
               avalanche-game.original.exe (skip this if you already have that backup).
            2. Copy Game Update\avalanche-game.exe into the game folder.
            3. In the launcher: Content -> Mods -> add the Mod\on-foot folder, and switch it on.

  Works with Enhanced Menus v3.0.2: this game update has its changes too. Install On-foot last.
  If the launcher updates the game or you use "Verify files", install again.


UNINSTALL
------------------------------------------------------------------------------------------
  Windows\UNINSTALL.bat (Linux: bash Linux/UNINSTALL.sh) removes the mod and asks whether to
  put back the game you had. To turn it off for a while, just switch the mod off in the
  launcher: the game then rides as always.


IF SOMETHING GOES WRONG
------------------------------------------------------------------------------------------
  D-pad down does nothing     Come to a full stop first, on the snow. Check that On-foot is
                              switched on in Content -> Mods, and start a new run.
  Still nothing               The game file isn't the one from this package: install again and
                              pick the folder you play from.


NEW IN v1.2.0
------------------------------------------------------------------------------------------
  - The hands hold the board: fingers round its edge, from the snow to the backpack.
  - Walking, running, sprinting and climbing are faster.
  - Feet, knees, back and hands fit the slope whichever way the rider faces on it.
  - A normal jump, landing sounds, a crouch after a high fall and a roll after a higher one.
  - The arms hang naturally standing still, and keep the balance in a skid and in the air.
  - Snowballs and their burst are lit like the snow on the map.


NEW IN v1.1.0
------------------------------------------------------------------------------------------
  - The right stick turns the camera smoothly, finer near the middle of the stick.
  - The rider steps off, crouches and picks the board up; it goes under the arm properly.
  - The board is swung over the shoulder onto the backpack to climb, and swung down again.
  - Getting back on: the board drops to the snow and the rider hops onto it.


CREDITS
------------------------------------------------------------------------------------------
  Project Avalanche: https://github.com/MnkyArts/ProjectAvalanche (MIT licence). The walking
  and running are read from your own copy of SSX at run time; no game files are included.
