--!strict
--[[
    Custom Menu Background v2.1.0 (Project Avalanche v0.4.3, Script API level 2) by Hydropwnix.

    The menu is a native page of the game: Options > Mods > Custom Menu Background. Give it a key there (Y on the
    Mods list): F3 opens it the way the old versions did.

    The game has a slot for exactly this, ava:movie/fe_background (the backdrop behind the globe): content.override
    puts one of the player's own files in it, a picture or a video ([permissions] files = image, movie), and
    content.setMoviePaused pauses a video there. The game drops a package's overrides when it stops, so the choice is
    kept in the package's storage and put back each time the game starts.
]]

type Row = { [string]: any }
type Choice = { id: string, kind: string }

local SLOT = "ava:movie/fe_background"
local NAME_MAX = 54 -- (a menu value is at most 64 characters, "Picture: " included)

local function say(text: string)
    -- (the game allows one HUD message a second per package: a second one is dropped, not an error)
    pcall(showHudMessage, "Custom Menu Background", text, 3)
end

local function short(s: string): string
    return if #s <= NAME_MAX then s else s:sub(1, NAME_MAX - 3) .. "..."
end

-- The choice ({ id, kind }) and whether a video is paused, kept in the package's storage.
local current: Choice? = nil
do
    local c = storage.get("current")
    if type(c) == "table" and type((c :: any).id) == "string" then
        current = { id = (c :: any).id, kind = tostring((c :: any).kind) }
    end
end
local paused: boolean = storage.get("paused") == true

-- The saved pictures and videos (the player's files the game keeps for this mod).
type Saved = { id: string, name: string, kind: string }
local saved: { Saved } = {}
local byId: { [string]: Saved } = {}

local function shown(name: string): string
    return (name:gsub("_", " "))
end

local function scan(): boolean
    local now: { Saved } = {}
    for _, kind in { "image", "movie" } do
        local ok, list = pcall(files.list, kind)
        if ok and type(list) == "table" then
            for _, f in list do
                table.insert(now, { id = f.id, name = shown(f.name), kind = kind })
            end
        end
    end
    local changed = #now ~= #saved
    if not changed then
        for i, s in now do
            if saved[i].id ~= s.id then
                changed = true
                break
            end
        end
    end
    if changed then
        saved = now
        byId = {}
        for _, s in saved do
            byId[s.id] = s
        end
    end
    return changed
end

local function remember()
    storage.set("current", current)
    storage.set("paused", paused)
end

-- Puts a saved picture or video behind the globe.
local function use(id: string, kind: string): boolean
    local ok, done = pcall(content.override, SLOT, id)
    if not ok or not done then
        say("Not shown: " .. tostring(done))
        return false
    end
    current = { id = id, kind = kind }
    if kind == "movie" and paused then
        pcall(content.setMoviePaused, SLOT, true)
    end
    remember()
    ui.refresh()
    return true
end

local function useDefault()
    pcall(content.clearOverride, SLOT)
    current = nil
    remember()
    ui.refresh()
end

local function choose(kind: string, title: string)
    local ok, why = pcall(files.pick, { kind = kind, title = title }, function(id: string?, err: string?)
        if id then
            scan()
            use(id, kind)
        elseif err then
            say(err)
        end
    end)
    if not ok then
        say(tostring(why))
    end
end

-- The menu -----------------------------------------------------------------------------------------------------------

local selected: string? = nil

local function items(kind: string): { Row }
    local out = {}
    for i, s in saved do
        if s.kind == kind then
            table.insert(out, {
                id = "b" .. i,
                label = short(s.name),
                value = if current and current.id == s.id then "In use" else "",
            })
        end
    end
    return out
end

local main: { Row } = {
    {
        id = "now",
        kind = "label",
        label = "Background",
        get = function()
            if not current then
                return "The game's own"
            end
            local s = byId[current.id]
            local name = if s then short(s.name) else "(missing file)"
            return (if current.kind == "movie" then "Video: " else "Picture: ") .. name
        end,
    },
    {
        id = "picture",
        kind = "action",
        label = "Choose a picture...",
        description = "A PNG or JPG. It fills the screen behind the globe without stretching.",
        run = function()
            choose("image", "Choose a menu background picture")
        end,
    },
    {
        id = "video",
        kind = "action",
        label = "Choose a video...",
        description = "A video (WEBM; with the Enhanced Menus game update also MP4, MOV, MKV, AVI and others, made "
            .. "ready with ffmpeg, which takes a minute). It loops without sound.",
        run = function()
            choose("movie", "Choose a menu background video")
        end,
    },
    {
        id = "pause",
        kind = "toggle",
        label = "Pause the video",
        description = "Holds a background video on its current frame.",
        get = function()
            return paused
        end,
        set = function(on: boolean)
            paused = on
            remember()
            if current and current.kind == "movie" then
                pcall(content.setMoviePaused, SLOT, on)
            end
        end,
    },
    {
        id = "default",
        kind = "action",
        label = "Use the game's background",
        run = useDefault,
    },
    { id = "savedpage", kind = "page", label = "Saved backgrounds", target = "saved" },
    {
        id = "folder",
        kind = "action",
        label = "Open the pictures folder",
        run = function()
            pcall(files.openFolder, "image")
        end,
    },
}

local savedPage: { Row } = {
    {
        id = "list",
        kind = "list",
        label = "Saved backgrounds",
        search = true,
        tabs = { { id = "image", title = "PICTURES" }, { id = "movie", title = "VIDEOS" } },
        get = function()
            return {
                { id = "image", title = "PICTURES", items = items("image") },
                { id = "movie", title = "VIDEOS", items = items("movie") },
            }
        end,
        pick = function(tab: string, item: string)
            local s = saved[tonumber(item:sub(2)) or 0]
            if s then
                selected = s.id
                ui.open("one")
            end
        end,
    },
}

local onePage: { Row } = {
    {
        id = "name",
        kind = "label",
        label = "Background",
        get = function()
            local s = selected and byId[selected]
            return if s then short(s.name) else "-"
        end,
    },
    {
        id = "use",
        kind = "action",
        label = "Use it",
        run = function()
            local s = selected and byId[selected]
            if s then
                use(s.id, s.kind)
            end
        end,
    },
    {
        id = "delete",
        kind = "action",
        label = "Delete it",
        description = "Removes the copy the game keeps (your original file stays where it was).",
        confirm = "Delete this saved background?",
        run = function()
            local s = selected and byId[selected]
            if not s then
                return
            end
            if current and current.id == s.id then
                useDefault()
            end
            local ok, why = pcall(files.remove, s.id)
            if not ok then
                say("Not deleted: " .. tostring(why))
            end
            scan()
            ui.open("saved")
        end,
    },
}

ui.menu({
    title = "Custom Menu Background",
    description = "Your own picture or video behind the globe in the game's menus.",
    pages = {
        { id = "main", title = "MENU BACKGROUND", subtitle = "Behind the globe", rows = main },
        { id = "saved", title = "SAVED BACKGROUNDS", rows = savedPage },
        { id = "one", title = "BACKGROUND", rows = onePage },
    },
})

-- Wiring -----------------------------------------------------------------------------------------------------------

scan()
if current then
    if byId[current.id] then
        use(current.id, current.kind)
    else
        -- (its file was deleted from the folder meanwhile)
        current = nil
        remember()
    end
end

local scannedAt = 0.0
addEventHandler("onClientRender", root, function()
    local now = os.clock()
    if now - scannedAt >= 3 then
        scannedAt = now
        if scan() then
            ui.refresh()
        end
    end
end)

print("custom-menu-background 2.1.0: running (Options > Mods > Custom Menu Background)")
