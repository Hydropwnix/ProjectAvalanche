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

local rebuild: () -> () = function() end -- (the menu, built again when what it shows changes: below)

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

-- The saved pictures and videos (the player's files the game keeps for this mod). A video's still (`<video>-preview`,
-- made by the Enhanced Menus game update with ffmpeg) is no background of its own: `previews` keeps it by the video's id.
type Saved = { id: string, name: string, kind: string, file: string }
local saved: { Saved } = {}
local byId: { [string]: Saved } = {}
local previews: { [string]: string } = {}

local function shown(name: string): string
    return (name:gsub("_", " "))
end

local function scan(): boolean
    local all: { Saved } = {}
    local movies: { [string]: string } = {} -- (a video's file name -> its id)
    for _, kind in { "image", "movie" } do
        local ok, list = pcall(files.list, kind)
        if ok and type(list) == "table" then
            for _, f in list do
                table.insert(all, { id = f.id, name = shown(f.name), kind = kind, file = f.name })
                if kind == "movie" then
                    movies[f.name] = f.id
                end
            end
        end
    end
    local now: { Saved } = {}
    local stills: { [string]: string } = {}
    for _, s in all do
        local movie = if s.kind == "image" then s.file:match("^(.+)%-preview$") else nil
        if movie and movies[movie] then
            stills[movies[movie]] = s.id
        else
            table.insert(now, s)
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
    for k, v in stills do
        if previews[k] ~= v then
            changed = true
        end
    end
    for k in previews do
        if not stills[k] then
            changed = true
        end
    end
    if changed then
        saved, previews = now, stills
        byId = {}
        for _, s in saved do
            byId[s.id] = s
        end
    end
    return changed
end

-- What a saved background looks like in a row: a picture itself, a video its still (none until it's made).
local function pictureOf(s: Saved?): string?
    if not s then
        return nil
    end
    return if s.kind == "image" then s.id else previews[s.id]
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
    rebuild()
    return true
end

local function useDefault()
    pcall(content.clearOverride, SLOT)
    current = nil
    remember()
    rebuild()
end

-- "Choose Image/Video...": one dialog for a picture or a video (`also`, the Enhanced Menus game update; a game
-- without it offers pictures only). The picked file's id says which it is.
local function choose()
    local function done(id: string?, err: string?)
        if id then
            scan()
            use(id, if id:find(":user/movie/", 1, true) then "movie" else "image")
        elseif err then
            say(err)
        end
    end
    local both: any = { kind = "image", also = "movie", title = "Choose a menu background picture or video" }
    local ok, why = pcall(files.pick, both, done)
    if not ok then
        ok, why = pcall(files.pick, { kind = "image", title = "Choose a menu background picture" }, done)
    end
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
                value = if current and current.id == s.id then "In Use" else "",
                picture = pictureOf(s),
            })
        end
    end
    return out
end

-- The main page: the background in use (its name, and a small look at it), the one button to choose a new one, the
-- pause (with a video only), the game's own back, and the saved ones.
local function mainRows(): { Row }
    local s = if current then byId[current.id] else nil
    local rows: { Row } = {
        {
            id = "now",
            kind = "label",
            label = "Background",
            picture = pictureOf(s),
            get = function()
                if not current then
                    return "Default"
                end
                local now = byId[current.id]
                return if now then short(now.name) else "(missing file)"
            end,
        },
        {
            id = "choose",
            kind = "action",
            label = "Choose Image/Video...",
            description = "A picture (PNG, JPG) or a video (WEBM; with the Enhanced Menus game update also MP4, MOV, "
                .. "MKV and others, made ready with ffmpeg, which takes a minute). It fills the screen behind the "
                .. "globe; a video loops without sound.",
            run = choose,
        },
    }
    if current and current.kind == "movie" then
        table.insert(rows, {
            id = "pause",
            kind = "toggle",
            label = "Pause Video",
            description = "Holds the background video on its current frame.",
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
        })
    end
    table.insert(rows, {
        id = "default",
        kind = "action",
        label = "Default Background",
        description = "The game's own background behind the globe.",
        run = useDefault,
    })
    table.insert(rows, { id = "savedpage", kind = "page", label = "Saved Backgrounds", target = "saved" })
    return rows
end

local savedPage: { Row } = {
    {
        id = "list",
        kind = "list",
        label = "Saved Backgrounds",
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
        label = "Use It",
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
        label = "Delete It",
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
            elseif previews[s.id] then
                pcall(files.remove, previews[s.id]) -- (a video's still goes with it)
            end
            scan()
            ui.open("saved")
        end,
    },
}

rebuild = function()
    local ok, why = pcall(ui.menu, {
        title = "Custom Menu Background",
        description = "Your own picture or video behind the globe in the game's menus.",
        pages = {
            { id = "main", title = "MENU BACKGROUND", subtitle = "Behind the globe", rows = mainRows() },
            { id = "saved", title = "SAVED BACKGROUNDS", rows = savedPage },
            { id = "one", title = "BACKGROUND", rows = onePage },
        },
    })
    if not ok then
        print("custom-menu-background: the menu is refused: " .. tostring(why))
    end
end

-- Wiring -----------------------------------------------------------------------------------------------------------

scan()
rebuild()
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
            rebuild()
        end
    end
end)

print("custom-menu-background 2.1.0: running (Options > Mods > Custom Menu Background)")
