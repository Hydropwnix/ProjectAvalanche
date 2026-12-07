--!strict
--[[
    Cheat Menu v2.1.0 (Project Avalanche v0.4.3) by Hydropwnix.

    With the Enhanced Menus v2 game update (it lets a mod's own menu have the arrows, Enter, the gamepad and the mouse:
    captureMenuKeys), the drawn cheat menu of v1.x: F1 or the left stick's click, with the settings of v2.0
    (lib/drawn.luau). Without it, the menu as a page of the game's Options > Mods (lib/native.luau).
]]

if typeof(captureMenuKeys) == "function" then
    require("lib/drawn")
else
    require("lib/native")
end
