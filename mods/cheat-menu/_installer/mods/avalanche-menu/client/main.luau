--[[
    Cheat Menu: entry point.

    Press F1 (see resource.toml [settings.keys]) in single player: in the game's menus or while riding (a gamepad's
    button opens it in the menus, or in a run while it's paused; nothing opens it in multiplayer). Arrows move and
    change, Enter selects, Backspace goes back. While the menu is open the game doesn't see those keys.

    To add more: put rows in a section (see lib/sections/profile.luau) and add them to the main page below, or
    register a whole page (format in lib/menu.luau); registered pages are listed under MORE on the main window.
]]

local Menu = require("lib/menu")
local profileSection = require("lib/sections/profile")

local function setting(name: string, fallback)
    local v = get(name)
    if v == nil then
        return fallback
    end
    return v
end

local settings = {
    keys = setting("keys", {}),
    credit_limit = setting("credit_limit", 999979999),
    target_level = setting("target_level", 10),
    set_credits = setting("set_credits", nil),
    menu_scale = setting("menu_scale", 0.7),
}

local menu = Menu.new(settings)
local profile = profileSection(settings)

-- The main window: the profile rows, then any other pages, then Close.
menu:register({
    id = "main",
    title = "Cheat Menu",
    build = function(m)
        local items = profile.rows(m)
        local more = {}
        for _, page in ipairs(m:registered()) do
            if page.id ~= "main" then
                table.insert(more, { kind = "page", text = page.entry or page.title or page.id, page = page.id })
            end
        end
        if #more > 0 then
            table.insert(items, { kind = "header", text = "More" })
            for _, row in ipairs(more) do
                table.insert(items, row)
            end
        end
        table.insert(items, { kind = "header", text = "" })
        table.insert(items, { kind = "action", text = "Close", desc = "Closes the cheat menu", run = function(mm) mm:close() end })
        return items
    end,
})

-- Example of an extra page (uncomment to see it listed under MORE):
-- menu:register({
--     id = "hello",
--     title = "Hello",
--     entry = "Hello page",
--     build = function(m)
--         return { { kind = "action", text = "Say hi", run = function(mm) mm:say("Hi") end } }
--     end,
-- })

-- Wiring ----------------------------------------------------------------------------------------------------------

-- Whether the game's pause menu is up in a run (needs the game build's isPaused).
local function paused(): boolean
    if isPaused == nil then
        return false
    end
    local ok, p = pcall(isPaused)
    return ok and p == true
end

-- A gamepad doesn't open the menu while riding (so a stray button press can't pop it up mid-ride), only with the
-- run paused; the keyboard always does, and the gamepad still closes it.
local function padOpenBlocked(key: string): boolean
    return not menu.isOpen
        and menu.keys[key] == "toggle"
        and (key:sub(1, 4) == "pad_" or key:sub(1, 3) == "dp_")
        and getLocalRider ~= nil
        and getLocalRider() ~= nil
        and not paused()
end

-- Single player only: in multiplayer (a server's session, or the server browser before one) the menu doesn't open,
-- and closes if it was open. Needs the game build's isMultiplayer (multiplayer-check.patch); without it, as before.
local function inMultiplayer(): boolean
    if isMultiplayer == nil then
        return false
    end
    local ok, mp = pcall(isMultiplayer)
    return ok and mp == true
end

addEventHandler("onClientKey", root, function(key, down)
    if down and padOpenBlocked(key) then
        return
    end
    if down and not menu.isOpen and menu.keys[key] == "toggle" and inMultiplayer() then
        return
    end
    menu:key(key, down)
end)

addEventHandler("onClientRender", root, function()
    if menu.isOpen and inMultiplayer() then
        menu:close()
    end
    profile.update()
    menu:render()
    menu:drawShortcut(0, "CHEAT MENU")
end)

addEventHandler("onClientResourceStop", resourceRoot, function()
    if captureMenuKeys then
        captureMenuKeys(false)
    end
end)

local toggles = settings.keys.toggle or {}
print("avalanche-menu: loaded; press " .. table.concat(toggles, " or ") .. " to open"
    .. (if captureMenuKeys == nil then " (this game build is missing profile-api.patch: the arrows won't work)" else ""))
