--!strict
--[[
    Enhanced Menus v3.0.0 (Project Avalanche v0.4.3, with the Enhanced Menus game update) by Hydropwnix.

    The menus themselves (Clean UI, Skip Intros, Custom Event Menus, Hidden Maps' Test Peak, HD Icons) are in the game
    update and come on with this mod. Its scripts are the three mods it took in:
      - Custom Menu Background (lib/background.luau): the mod's page in Options > Mods > Enhanced Menus.
      - The cheat menu (lib/cheats): F1 or the left stick's click, while Cheat Menu is on.
      - The music player (lib/music): F2 or the right stick's click, while Music Menu is on.
    Cheat Menu and Music Menu are the mod's Settings (Options > Mods > Enhanced Menus > Settings), both on at first;
    switching one takes effect at once. What the old mods kept (the cheats' switches, your songs, playlists and
    favourites, your backgrounds) the game update carries over to this mod the first time it runs.
]]

require("lib/background")

if typeof(captureMenuKeys) ~= "function" then
    print("enhanced-menus: the cheat menu and the music player need the Enhanced Menus game update")
    return
end

type Part = { setEnabled: (boolean) -> () }
local parts: { [string]: { load: () -> any, loaded: Part? } } = {
    cheat_menu = {
        load = function()
            return require("lib/cheats/drawn")
        end,
    },
    music_menu = {
        load = function()
            return require("lib/music/player")
        end,
    },
}

local function switch(name: string, on: boolean)
    local part = parts[name]
    if not part then
        return
    end
    if part.loaded then
        part.loaded.setEnabled(on)
    elseif on then
        -- (loaded the first time it's on: off from the start, it never runs at all)
        local ok, got = pcall(part.load)
        if ok and type(got) == "table" then
            part.loaded = got :: any
        else
            print("enhanced-menus: " .. name .. " did not start: " .. tostring(got))
        end
    end
end

for name in parts do
    switch(name, get(name) ~= false)
end

addEventHandler("onClientSettingChange", root, function(name: string, value: any)
    switch(name, value ~= false)
end)
