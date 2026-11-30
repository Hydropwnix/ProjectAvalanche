--[[
    Custom Menu Background: your own picture or video behind the globe in the game's menus.

    F3 on the main menu (see resource.toml [settings.keys]) opens a small menu: "Choose a picture or video..." shows
    Windows' file picker; the picked file is shown behind the globe at once, and again every time the game starts. A
    video that isn't AV1 WebM already is converted first (needs ffmpeg). Every pick is saved, with a small preview, in
    the list on the left: pick one to show it again, or delete it. "Use default background" puts the original back.

    Needs the game update that comes with this mod: chooseMenuBackground / clearMenuBackground / getMenuBackground,
    getMenuBackgrounds / useMenuBackground / deleteMenuBackground, setMenuBackgroundPaused.

    A file already saved isn't saved twice (picking it again shows the saved one). A video showing has a play / pause
    row at the top of the saved list; the game remembers which for the next start.
]]

local Menu = require("lib/menu")

local function setting(name: string, fallback)
    local v = get(name)
    if v == nil then
        return fallback
    end
    return v
end

local keys = table.clone(setting("keys", {}))
-- A saved background's options (\\, Y or a right click), for a resource.toml from before there were any.
keys.context = keys.context or { "\\", "pad_y" }

local settings = {
    keys = keys,
    menu_scale = setting("menu_scale", 0.7),
}

local menu = Menu.new(settings)
local supported = chooseMenuBackground ~= nil and clearMenuBackground ~= nil and getMenuBackground ~= nil

local hasLibrary = getMenuBackgrounds ~= nil and useMenuBackground ~= nil and deleteMenuBackground ~= nil
-- A video background's play / pause (remembered by the game for the next start).
local hasPause = setMenuBackgroundPaused ~= nil

type Status = {
    state: string,
    kind: string?,
    name: string,
    progress: number,
    message: string,
    id: string?,
    paused: boolean?,
}
type Saved = { id: string, kind: string, name: string, thumb: string? }

-- The saved backgrounds, newest first.
local function saved(): { Saved }
    if hasLibrary then
        local ok, list = pcall(getMenuBackgrounds)
        if ok and type(list) == "table" then
            return list :: any
        end
    end
    return {}
end

local function current(): Status
    if supported then
        local ok, s = pcall(getMenuBackground)
        if ok and type(s) == "table" then
            return s :: any
        end
    end
    return { state = "none", kind = nil, name = "", progress = 0, message = "" }
end

-- Asking once at the start tells the game this mod looks after the background: with nothing picked, the menus show
-- SSX's own light-blue backdrop (not another mod's background movie).
current()

-- What the background is now, in a few words.
local function showing(s: Status): string
    if s.state == "picking" then
        return "Picking a file..."
    elseif s.state == "converting" then
        return string.format("Making the video ready: %d%%", math.floor((s.progress or 0) * 100 + 0.5))
    elseif s.state == "ready" then
        return (if s.kind == "video" then "Video: " else "Picture: ") .. s.name
    elseif s.state == "failed" then
        -- (what showed before may still show)
        for _, e in ipairs(saved()) do
            if e.id == s.id then
                return (if e.kind == "video" then "Video: " else "Picture: ") .. e.name
            end
        end
        return "Default SSX background"
    end
    return "Default SSX background"
end

local function busy(s: Status): boolean
    return s.state == "picking" or s.state == "converting"
end

local function deleteSaved(m, e: Saved)
    if busy(current()) then
        m:warn("Wait for the video to be ready first")
        return
    end
    m:confirm("Delete this background?", e.name, "DELETE", function(m2)
        if deleteMenuBackground(e.id) then
            m2:say("Deleted " .. e.name)
        else
            m2:warn("Couldn't delete it")
        end
    end)
end

menu:register({
    id = "main",
    title = "Menu Background",
    width = 400,
    build = function(m)
        local items = {}
        if not supported then
            table.insert(items, { kind = "label", text = "This needs the game update that comes with" })
            table.insert(items, { kind = "label", text = "this mod: run its INSTALL.bat again, then" })
            table.insert(items, { kind = "label", text = "restart the game." })
            table.insert(items, { kind = "action", text = "Close", run = function(mm) mm:close() end })
            return items
        end
        table.insert(items, { kind = "header", text = "Currently applied" })
        table.insert(items, {
            kind = "label",
            text = function()
                return showing(current())
            end,
        })
        table.insert(items, { kind = "header", text = "Background" })
        table.insert(items, {
            kind = "action",
            text = "Choose a picture or video...",
            desc = function()
                local s = current()
                if s.state == "failed" and s.message ~= "" then
                    return s.message
                end
                return "Pick a picture or video from your PC; it's added to your saved backgrounds"
            end,
            run = function(mm)
                if chooseMenuBackground() then
                    mm:say("Pick a picture or a video in the window that opened", nil, 6)
                else
                    local s = current()
                    if s.state == "converting" then
                        mm:warn("Wait for the video to be ready first")
                    elseif s.state == "picking" then
                        mm:warn("The file window is already open (it may be behind the game: Alt+Tab)")
                    else
                        mm:warn("Not available in multiplayer")
                    end
                end
            end,
        })
        table.insert(items, {
            kind = "action",
            text = "Use default background",
            desc = "Shows the game's original background (your saved ones are kept)",
            run = function(mm)
                local s = current()
                if s.state == "none" then
                    mm:say("The default background is already showing")
                    return
                end
                clearMenuBackground()
                mm:say("Back to the default background")
            end,
        })
        table.insert(items, { kind = "header", text = "" })
        table.insert(items, {
            kind = "action",
            text = "Close",
            desc = "Closes this menu",
            run = function(mm)
                mm:close()
            end,
        })
        return items
    end,
    -- The saved backgrounds, left of the page, each with a small preview.
    side = if hasLibrary then {
        title = "Saved",
        -- Tucked behind the page until its tab (or the left arrow) slides it out, as the music player's songs.
        drawer = true,
        width = 400, -- (no wider than the page, so it hides behind it when tucked away)
        rowH = 46,
        toLabel = "SAVED",
        backLabel = "MENU",
        tabDesc = "Your saved pictures and videos",
        footer = function(list)
            local n = #saved()
            return if n == 1 then "1 saved" else n .. " saved"
        end,
        build = function(m, query: string)
            local items = {}
            local list = saved()
            if #list == 0 then
                table.insert(items, { kind = "label", text = "Nothing saved yet: the pictures and" })
                table.insert(items, { kind = "label", text = "videos you choose are kept here." })
                return items
            end
            local now = current()
            local showingId = now.id
            -- A video showing: play / pause it (kept as it is for the next start).
            if hasPause and now.state == "ready" and now.kind == "video" then
                local paused = now.paused == true
                table.insert(items, {
                    kind = "action",
                    text = if paused then "Play video" else "Pause video",
                    icon = if paused then "play" else "pause",
                    iconColor = tocolor(255, 255, 255, 255),
                    value = if paused then "PAUSED" else "PLAYING",
                    desc = if paused
                        then "Plays the video behind the globe again"
                        else "Holds the video behind the globe where it is (it stays paused next time)",
                    run = function(mm)
                        if setMenuBackgroundPaused(not paused) then
                            mm:say(if paused then "Playing " .. now.name else "Paused " .. now.name)
                        else
                            mm:warn("Couldn't do that just now")
                        end
                    end,
                })
            end
            for _, e in ipairs(list) do
                local isShowing = e.id == showingId
                table.insert(items, {
                    kind = "action",
                    text = e.name,
                    value = if e.kind == "video" then "Video" else "Picture",
                    mark = if isShowing then "check" else nil,
                    hot = isShowing,
                    thumb = e.thumb or false,
                    desc = if isShowing then "Currently applied" else "Apply this behind the globe",
                    run = function(mm)
                        if isShowing then
                            mm:say("It's already applied")
                        elseif busy(current()) then
                            mm:warn("Wait for the video to be ready first")
                        elseif useMenuBackground(e.id) then
                            mm:say("Showing " .. e.name)
                        else
                            mm:warn("Couldn't show it")
                        end
                    end,
                    on = { context = function(mm)
                        deleteSaved(mm, e)
                    end },
                    onLabel = { context = "DELETE" },
                })
            end
            return items
        end,
    } else nil,
    -- Says when a picked file is ready (or couldn't be used) while the menu is open; rebuilds the list when the saved
    -- backgrounds change (one added, deleted, shown, or its preview made).
    update = function(m)
        local s = current()
        local key = s.state .. "|" .. s.name .. "|" .. (s.message or "")
        if m.bgLast ~= nil and m.bgLast ~= key then
            if s.state == "ready" and s.message ~= "" then
                -- (a file already saved: shown, not saved again)
                m:say(s.message, nil, 5)
            elseif s.state == "ready" then
                m:say((if s.kind == "video" then "Video" else "Picture") .. " set: " .. s.name, nil, 5)
            elseif s.state == "failed" then
                m:warn(s.message ~= "" and s.message or ("Couldn't use " .. s.name))
            end
        end
        m.bgLast = key
        local parts = { (s.id or "") .. (if s.paused then "p" else "") }
        for _, e in ipairs(saved()) do
            table.insert(parts, e.id .. (if e.thumb then "+" else "-"))
        end
        local sig = table.concat(parts, ",")
        if m.bgSig ~= nil and m.bgSig ~= sig then
            m:refresh()
        end
        m.bgSig = sig
    end,
})

-- Wiring ----------------------------------------------------------------------------------------------------------

local function inMultiplayer(): boolean
    if isMultiplayer == nil then
        return false
    end
    local ok, mp = pcall(isMultiplayer)
    return ok and mp == true
end

-- Only on the menus with the globe zoomed out (the main menu's view, where the background shows around it).
local function available(): boolean
    if inMultiplayer() then
        return false
    end
    local check = isGlobeZoomedOut or isMainMenu
    if check == nil then
        return true
    end
    local ok, yes = pcall(check)
    return ok and yes == true
end

-- (L3+R3 together opens it too: only where F3 would)
menu.canOpen = available

addEventHandler("onClientKey", root, function(key, down)
    if down and not menu.isOpen and menu.keys[key] == "toggle" and not available() then
        return
    end
    menu:key(key, down)
end)

addEventHandler("onClientRender", root, function()
    if menu.isOpen and inMultiplayer() then
        menu:close()
    end
    menu:render()
    -- The main menu's shortcut hint, after the cheat menu's (F1) and the music player's (F2).
    menu:drawShortcut(2, "BACKGROUND")
end)

addEventHandler("onClientResourceStop", resourceRoot, function()
    if captureMenuKeys then
        captureMenuKeys(false)
    end
end)

local toggles = settings.keys.toggle or {}
print("custom-menu-background: loaded; press " .. table.concat(toggles, " or ") .. " to open"
    .. (if supported then "" else " (this game build has no menu background support: install the game update)"))
