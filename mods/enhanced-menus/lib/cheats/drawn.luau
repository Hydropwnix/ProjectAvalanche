--[[
    Enhanced Menus' cheat menu (Project Avalanche v0.4.4): the Cheat Menu of v2.1, now a part of Enhanced Menus
    (client/init.luau runs it while Cheat Menu is on in Options > Mods > Enhanced Menus). The drawn window
    of v1.x. F1 or the left stick's click (resource.toml [settings]) in single player: on its screen and in its menus,
    or in a run while it's paused (the keyboard opens it while riding too). Arrows move and change, Enter selects,
    Backspace goes back; the mouse works too. Its rows are the settings of v2.0's Options > Mods page
    (lib/sections/cheats.luau).
]]

local Menu = require("lib/cheats/menu")
local Compat = require("lib/compat")
local Capture = require("lib/capture")
local cheatsSection = require("lib/cheats/rows")

local function setting(name: string, fallback)
    local ok, v = pcall(get, name)
    if not ok or v == nil then
        return fallback
    end
    return v
end

local keys = setting("cheat_keys", nil)
if type(keys) ~= "table" then
    keys = {
        toggle = { "f1", "pad_ls" },
        up = { "up", "dp_up" },
        down = { "down", "dp_down" },
        decrease = { "left", "dp_left" },
        increase = { "right", "dp_right" },
        select = { "enter", "pad_a" },
        back = { "bksp", "pad_b" },
    }
end

local settings = { keys = keys, menu_scale = setting("menu_scale", 0.7) }
local menu = Menu.new(settings)
local cheats = cheatsSection(settings)

menu:register({
    id = "main",
    title = "Cheat Menu",
    subtitle = "Single Player Only",
    build = function(m)
        local items = cheats.rows(m)
        table.insert(items, { kind = "header", text = "" })
        table.insert(items, {
            kind = "action",
            text = "Close",
            desc = "Closes the cheat menu",
            run = function(mm)
                mm:close()
            end,
        })
        return items
    end,
})

-- Wiring ----------------------------------------------------------------------------------------------------------

local function riding(): boolean
    local ok, r = pcall(getLocalRider)
    return ok and r ~= nil
end

-- A gamepad doesn't open the menu while riding (a stray click can't pop it up mid-ride), only with the run paused;
-- the keyboard always does, and the gamepad still closes it.
local function padOpenBlocked(key: string): boolean
    return not menu.isOpen
        and menu.keys[key] == "toggle"
        and (key:sub(1, 4) == "pad_" or key:sub(1, 3) == "dp_")
        and riding()
        and not Compat.isPaused()
        and not Compat.isResults()
end

-- Cheat Menu (Options > Mods > Enhanced Menus): off, the menu is closed, F1 does nothing and the game's
-- own rules are back (client/init.luau switches it).
local enabled = true

addEventHandler("onClientKey", root, function(key, down)
    if not enabled or (down and padOpenBlocked(key)) then
        return
    end
    -- Single player only: it opens on the single player screen, its menus and its runs (online the game refuses the
    -- switches anyway).
    if down and not menu.isOpen and menu.keys[key] == "toggle" and not Compat.isSingleplayer() then
        return
    end
    local k = if menu.isOpen then Capture.key(key, down) else key
    if k then
        menu:key(k, down)
    end
end)

-- The switches back in the game at the start, and again once a network session is over.
cheats.applyAll()
local wasOnline = Compat.isMultiplayer()

addEventHandler("onClientRender", root, function()
    local online = Compat.isMultiplayer()
    local single = Compat.isSingleplayer()
    if not single and menu.isOpen then
        menu:close()
    end
    if wasOnline and not online and enabled then
        cheats.applyAll()
    end
    wasOnline = online
    menu:render()
    if enabled and single then
        menu:drawShortcut(0, "CHEAT MENU")
    end
end)

addEventHandler("onClientResourceStop", resourceRoot, function()
    pcall(captureMenuKeys, false)
end)

local function setEnabled(on: boolean)
    if on == enabled then
        return
    end
    enabled = on
    if on then
        if not Compat.isMultiplayer() then
            cheats.applyAll()
        end
    else
        menu:close()
        cheats.resetAll()
    end
end

print("enhanced-menus: cheat menu: press " .. table.concat(keys.toggle or {}, " or ") .. " to open it")

return { setEnabled = setEnabled }
