--!strict
--[[
    Custom Music Player v3.1.0 (Project Avalanche v0.4.3) by Hydropwnix.

    With the Enhanced Menus v2 game update (it lets a mod's own menu have the arrows, Enter, the gamepad and the mouse:
    captureMenuKeys), the music player of v2.x as it was: F2 or the right stick's click, in the menus and on the pause
    screen (lib/player.luau). Without it, the player as a page of the game's Options > Mods (lib/native.luau).
]]

if typeof(captureMenuKeys) == "function" then
    require("lib/player")
else
    require("lib/native")
end
