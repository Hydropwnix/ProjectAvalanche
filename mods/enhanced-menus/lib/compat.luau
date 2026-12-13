--!strict
--[[
    The cheat menu of v1.x and the music player of v2.x (Project Avalanche v0.4.2) on v0.4.3's Script API level 2: the
    calls they made of the old game build (musicPlayer, musicVolume, getCustomMusic, getScreen's old fields, isMainMenu,
    isPaused, isMultiplayer, playMenuSound...) made of the level-2 ones (music.*, files.*, game.getState, getScreen,
    playSound).

    Your songs are the player's own audio files, kept by the game in this mod's songs folder (files.list("audio")),
    read again every few seconds: songs added, removed or renamed there come into the player by themselves.
]]

local C = {}

local function state(): any
    local ok, s = pcall(game.getState)
    return if ok then s else nil
end

-- The window as the old getScreen gave it: its edges in the stage's units (the stage is 1280 x 720).
function C.getScreen(): any
    local ok, s = pcall(getScreen)
    if not ok or not s or s.stageWidth <= 0 or s.stageHeight <= 0 then
        return nil
    end
    local kx, ky = 1280 / s.stageWidth, 720 / s.stageHeight
    return {
        width = s.width,
        height = s.height,
        left = -s.stageX * kx,
        top = -s.stageY * ky,
        right = (s.width - s.stageX) * kx,
        bottom = (s.height - s.stageY) * ky,
    }
end

-- The game's main menu (Project Avalanche's own, "avahub", where v2.x showed the player's shortcut);
-- also a run's results screen: where the shortcut hints show.
function C.isMainMenu(): boolean
    local s = state()
    return s ~= nil and (s.state == "main_menu" or (s.state == "menu" and s.view == "avahub") or s.state == "results")
end

-- The single player screen (the game's own main menu: World Tour, Explore...) and everything under it, its runs too:
-- where the cheat menu is. Not the start's menu (Singleplayer / Multiplayer / Maps...), its pages (the game's own
-- "ava..." views) or a network session.
function C.isSingleplayer(): boolean
    local s = state()
    if s == nil or s.session == true or s.state == "boot" then
        return false
    end
    if s.state == "menu" then
        return s.view ~= nil and s.view:sub(1, 3) ~= "ava"
    end
    return true
end

-- A run's results screen (the run over): the menus open there as in the game's menus, the gamepad's toggle too.
function C.isResults(): boolean
    local s = state()
    return s ~= nil and s.state == "results"
end

function C.isPaused(): boolean
    local s = state()
    return s ~= nil and s.state == "paused"
end

function C.riding(): boolean
    local s = state()
    return s ~= nil and (s.state == "ride" or s.state == "paused" or s.state == "results")
end

-- A network session (a server's, or joining one): the cheats are single player only.
function C.isMultiplayer(): boolean
    local s = state()
    return s ~= nil and s.session == true
end

-- The run's kind of event, as the old getInstance's mode began (race..., trick..., survive...).
function C.getInstance(): any
    local s = state()
    if s and s.event then
        return { mode = s.event }
    end
    local ok, inst = pcall(getInstance)
    return if ok then inst else nil
end

function C.playMenuSound(kind: string): boolean
    local ok, done = pcall(playSound, kind)
    return ok and done == true
end

-- Music ----------------------------------------------------------------------------------------------------------

local volume = 1

-- How loud a song can go: up to 1.5 (150%) with the Enhanced Menus game update, which takes a level over 1; the game as it
-- is refuses one (asked here, before any song plays).
C.maxVolume = if pcall(music.setVolume, 1.5) then 1.5 else 1
pcall(music.setVolume, volume)
local lengths: { [string]: number } = {}

-- The old player's control: "play" id [from] [fade], "pause", "resume", "stop", "seek" secs, "menuMusic" on|off.
function C.musicPlayer(cmd: string, a: string?, b: string?, c: string?)
    if cmd == "play" then
        local options: { [string]: number } = {}
        local from, fade = tonumber(b or ""), tonumber(c or "")
        if from and from > 0 then
            options.from = from
        end
        options.fade = if fade and fade > 0 then math.min(fade, 10) else 0.3
        local played = music.play(a :: string, options)
        if not played then
            error("the game didn't play it", 2)
        end
        pcall(music.setVolume, volume)
    elseif cmd == "pause" then
        pcall(music.pause)
    elseif cmd == "resume" then
        pcall(music.resume)
    elseif cmd == "stop" then
        pcall(music.stop, 0.5)
    elseif cmd == "seek" then
        local secs = tonumber(a or "") or 0
        if not music.seek(math.max(secs, 0)) then
            error("the song can't be moved through now", 2)
        end
    elseif cmd == "menuMusic" then
        -- The game's own menu music on or off (off: none of it in the menus, your songs only). Needs the Enhanced
        -- Menus game update's music.setGameMenuMusic; without it the game's music plays whenever none of yours does.
        local set = (music :: any).setGameMenuMusic
        if set then
            pcall(set, a ~= "off")
        end
    end
end

function C.musicVolume(v: number)
    volume = math.clamp(v, 0, C.maxVolume)
    pcall(music.setVolume, volume)
end

-- The song playing now ({ id, position, length, playing }), when it's this mod's.
function C.song(): any
    local ok, st = pcall(music.getState)
    if not ok or not st then
        return nil
    end
    -- (a song starts at 100% once it's read, a moment after it was asked for: the level asked for then is lost, so it's
    -- given again)
    if type(st.volume) == "number" and math.abs(st.volume - volume) > 0.005 then
        pcall(music.setVolume, volume)
    end
    if st.length and st.length > 0 then
        lengths[st.id] = st.length
    end
    return st
end

function C.length(id: string): number?
    return lengths[id]
end

-- Your songs (the songs folder) ----------------------------------------------------------------------------------

local RESCAN = 3.0
local serial = 0
local lastList = ""
local lastCount: number? = nil
local lines: { string } = {}
local nextScan = 0
local message = ""

local function titleCase(s: string): string
    return (s:gsub("(%a)([%w']*)", function(x, y)
        return x:upper() .. y
    end))
end

-- A song's name from its file's ("artist_-_title" or "title": the game keeps player files as a-z 0-9 _ -), or from
-- the name you gave the file ("Artist & Co - Song (feat. Someone)": the Enhanced Menus game update keeps it as the
-- file's title), symbols and all, a number in front ("12 - ") left off.
local function named(name: string, given: string?, by: string?): (string, string?)
    if given and given ~= "" and by and by ~= "" then
        return given, by -- (the file's own tags)
    end
    if given and given ~= "" then
        local plain = given:gsub("^%d+%s*%-%s+", "")
        local artist, title = plain:match("^(.-)%s+%-%s+(.+)$")
        if artist and artist ~= "" then
            return title :: string, artist
        end
        return plain, nil
    end
    local base = name:gsub("%.[%w]+$", ""):gsub("^%d+_%-_", "")
    local artist, title = base:match("^(.-)_%-_(.+)$")
    if artist and artist ~= "" then
        return titleCase((title :: string):gsub("_", " ")), titleCase(artist:gsub("_", " "))
    end
    return titleCase(base:gsub("_", " ")), nil
end

local game = require("lib/music/songs").game

local function scan(now: number)
    if now < nextScan then
        return
    end
    nextScan = now + RESCAN
    local ok, list = pcall(files.list, "audio")
    if not ok or type(list) ~= "table" then
        return
    end
    local ids = {}
    for _, f in list do
        table.insert(ids, f.id .. "	" .. (f.title or "") .. "	" .. (f.artist or ""))
    end
    table.sort(ids)
    local key = table.concat(ids, "\n")
    if key == lastList and serial > 0 then
        return
    end
    local had = lastCount
    lastList, lastCount = key, #list
    serial += 1
    local out = { "folder\tShows the songs folder in Explorer (drop MP3, M4A, OGG, FLAC or WAV files in)" }
    for i, f in list do
        local title, artist = named(f.name, f.title, f.artist)
        local secs = lengths[f.id]
        table.insert(out, table.concat({ "m", f.id, title, artist or "", if secs then tostring(secs) else "", tostring(i), "" }, "\t"))
    end
    for _, g in game do
        table.insert(out, table.concat({ "g", g.id, g.title, g.artist or "", "", tostring(g.order or ""), "" }, "\t"))
    end
    lines = out
    message = if had == nil then "songs found" elseif #list > had then "songs added"
        elseif #list < had then "songs removed" else "songs updated"
end

-- As the old game build followed the songs folder: the state and the song list (lines: "folder", then "m" yours and
-- "g" the game's: the id, the title, the artist, the seconds, its place, the flags).
function C.getCustomMusic(): any
    scan(os.clock())
    return { state = "watching", serial = serial, message = message }
end

function C.getCustomMusicSongs(): { string }
    return lines
end

-- "Open the songs folder": the game's own folder of this mod's songs.
function C.openFolder(_: string?): boolean
    local ok, done = pcall(files.openFolder, "audio")
    return ok and done == true
end

-- "Add songs...": the game's file dialog; the song comes into the list at the next look.
function C.addSongs(done: (string?, string?) -> ())
    local ok, why = pcall(files.pick, { kind = "audio", title = "Add a song to the music player" }, function(id: string?, err: string?)
        nextScan = 0
        done(id, err)
    end)
    if not ok then
        done(nil, tostring(why))
    end
end

-- Deletes a song of yours from the songs folder (the game's copy: your original file elsewhere is never touched).
function C.deleteSong(id: string): boolean
    local ok, done = pcall(files.remove, id)
    nextScan = 0
    return ok and done == true
end

return C
