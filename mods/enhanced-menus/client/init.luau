--!strict
--[[
    Enhanced Menus v3.1.4 (Project Avalanche v0.4.4) by Hydropwnix.

    Its scripts are the three mods it took in, and run on the game as it is:
      - Custom Menu Background (lib/background.luau): the mod's page in Options > Mods > Enhanced Menus.
      - The cheat menu (lib/cheats): F1 or the left stick's click, while Cheat Menu is on.
      - The music player (lib/music): F2 or the right stick's click, while Music Menu is on.
    The menus themselves (Clean UI, Skip Intros, Custom Event Menus, Hidden Maps' Test Peak, HD Icons) are in the
    Enhanced Menus game update, for those who have it, and come on with this mod.
    Cheat Menu and Music Menu are switches on the mod's page (Options > Mods > Enhanced Menus), below Custom Menu
    Background, both on at first; switching one takes effect at once and is kept in the mod's storage. What the old mods kept (the cheats' switches, your songs, playlists and
    favourites, your backgrounds) the game update carries over to this mod the first time it runs.
]]

local Background = require("lib/background")

if typeof(captureMenuKeys) ~= "function" then
    print("enhanced-menus: the cheat menu and the music player need Project Avalanche v0.4.4")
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

-- On unless switched off (v3.0 kept them as the mod's settings: a switch turned off there stays off).
local function isOn(name: string): boolean
    local v = storage.get(name)
    if v == nil then
        local ok, was = pcall(get, name)
        v = if ok then was else nil
    end
    return v ~= false
end

local rows = {
    { name = "cheat_menu", label = "Cheat Menu (F1)", description = "The cheat menu: F1 or the left stick's click." },
    {
        name = "music_menu",
        label = "Music Menu (F2)",
        description = "The music player for your own songs: F2 or the right stick's click (F6 play / pause, F7 previous, F8 next).",
    },
}
for _, r in rows do
    local name = r.name
    switch(name, isOn(name))
    Background.addHubRow({
        id = name,
        kind = "toggle",
        label = r.label,
        description = r.description,
        get = function()
            return isOn(name)
        end,
        set = function(on: boolean)
            storage.set(name, on)
            switch(name, on)
        end,
    })
end
