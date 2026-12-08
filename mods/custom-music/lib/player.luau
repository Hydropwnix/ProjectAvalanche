--[[
    Custom Music Player v3.1.0 (Project Avalanche v0.4.3, with the Enhanced Menus v2 game update) by Hydropwnix.

    The music player of v2.x, as it was: F2 (or the right stick's click on a gamepad) opens it in the menus and on the
    pause screen, with the player card (PREVIOUS / PLAY-PAUSE / NEXT, the mode, the time bar, the volume), its settings,
    and the song list in the drawer beside it (tabs for Favorites and your playlists, search, edit mode, the RACE IT! /
    TRICK IT! / SURVIVE IT! playlists).

    Your songs: the game keeps them in this mod's songs folder ("Open songs folder" or "Add songs..." in the player;
    MP3, M4A, OGG, FLAC, WAV). Songs added there, removed or renamed come into the player by themselves. The game's
    own songs are in the player too (Game soundtrack).

    lib/compat.luau makes the calls of v2.x's game build of the level-2 ones; the keys (the arrows, Enter, the
    gamepad's buttons) and captureMenuKeys come with the Enhanced Menus v2 game update. Without it, client/init.luau
    runs lib/native.luau instead: the player as a page of the game's Options > Mods.
]]

local Compat = require("lib/compat")
local musicPlayer, musicVolume, openFolder = Compat.musicPlayer, Compat.musicVolume, Compat.openFolder
local getCustomMusic, getCustomMusicSongs = Compat.getCustomMusic, Compat.getCustomMusicSongs
local isPaused, getInstance = Compat.isPaused, Compat.getInstance
local getScreen = Compat.getScreen
local playMusic: any = nil

local Menu = require("lib/menu")
local Format = require("lib/format")
local Library = require("lib/songs")

-- Everything the Options > Mods page held is in the player's own window: the package leaves the Mods list (a game
-- update without `ui.hideFromMods` keeps it there).
do
    local hide = (ui :: any).hideFromMods
    if typeof(hide) == "function" then
        pcall(hide)
    end
end

local function setting(name: string, fallback)
    local v = get(name)
    if v == nil then
        return fallback
    end
    return v
end

-- Without the cheat menu's game patch (captureMenuKeys) scripts don't get the arrows, Enter or Backspace: the
-- numpad steers the overlay instead (8 / 2 move, 4 / 6 pick a button, 5 presses, 0 goes back).
local keyPatch = captureMenuKeys ~= nil
local fullPlayer = musicPlayer ~= nil
local keys = setting("keys", nil)
if type(keys) ~= "table" then
    keys = {
        toggle = { "f2", "pad_rs" },
        up = { "up", "dp_up" },
        down = { "down", "dp_down" },
        decrease = { "left", "dp_left" },
        increase = { "right", "dp_right" },
        select = { "enter", "pad_a" },
        back = { "bksp", "pad_b" },
        remove = { "del", "num_dec" },
        context = { "\\", "pad_y" },
        prev_tab = { "[", "pad_lb" },
        next_tab = { "]", "pad_rb" },
    }
end
if not keyPatch then
    keys = {
        toggle = keys.toggle or { "f2" },
        up = { "num_8", "[" },
        down = { "num_2", "]" },
        decrease = { "num_4", "," },
        increase = { "num_6", "." },
        select = { "num_5", "/" },
        back = { "num_0", "\\" },
        remove = keys.remove or { "del", "num_dec" },
        -- ([ ] and \ steer the overlay here, so the song options and the tabs have the gamepad and the numpad.)
        context = { "pad_y", "num_mul" },
        prev_tab = { "pad_lb", "num_7" },
        next_tab = { "pad_rb", "num_9" },
    }
else
    -- A song's options (Y, \ or a right click) and the songs list's tabs ([ and ], or LB and RB), for a
    -- resource.toml from before they were there.
    keys = table.clone(keys)
    keys.context = keys.context or { "\\", "pad_y" }
    keys.prev_tab = keys.prev_tab or { "[", "pad_lb" }
    keys.next_tab = keys.next_tab or { "]", "pad_rb" }
end

local menu = Menu.new({ keys = keys, menu_scale = setting("menu_scale", 0.7) })
menu.buttonAt["Player"] = 2 -- PLAY / PAUSE first
local package = getResourceName()

-- Songs ------------------------------------------------------------------------------------------------------------

-- `key` is what the removed list keeps: your song's id from Update Custom Music, or the game song's own id.
-- `out`: a song of yours Update Custom Music left out of the game because it was removed (until it runs again).
type Song = {
    id: string, key: string, title: string, artist: string?, seconds: number?, mine: boolean, out: boolean?, order: number?,
    fresh: boolean?,
}

local allMine: { Song } = {}
local allTheirs: { Song } = {}
local songsFolder: string? = nil
-- The songs from a song list (lib/songs.luau's, or the one the game hands over while it follows your songs folder).
local function readLibrary(lib)
    allMine, allTheirs = {}, {}
    songsFolder = if lib.folder and lib.folder ~= "" then lib.folder else nil
    for _, s in ipairs(lib.songs or {}) do
        table.insert(allMine, {
            id = if string.find(s.id, ":", 1, true) then s.id else package .. ":music/" .. s.id, key = s.id,
            title = s.title, artist = s.artist, seconds = s.seconds,
            mine = true, out = s.out == true, order = s.order, fresh = s.fresh == true,
        })
    end
    for _, s in ipairs(lib.game or {}) do
        table.insert(allTheirs, {
            id = s.id, key = s.id, title = s.title, artist = s.artist, seconds = s.seconds, mine = false, order = s.order,
        })
    end
end
readLibrary(Library)

-- The game's song list (getCustomMusicSongs: lib/songs.tsv's lines, a song a line: "m" yours or "g" the game's, the
-- id, the title, the artist, the seconds, its place, then the flags "o" out and "f" fresh; first the folder) as a
-- lib/songs.luau table.
local function libraryOf(lines: { string })
    local lib = { folder = "", songs = {}, game = {} }
    for _, line in ipairs(lines) do
        local p = string.split(line, "\t")
        if p[1] == "folder" then
            lib.folder = p[2] or ""
        elseif (p[1] == "m" or p[1] == "g") and p[2] and p[2] ~= "" then
            local flags = p[7] or ""
            table.insert(if p[1] == "m" then lib.songs else lib.game, {
                id = p[2], title = if p[3] and p[3] ~= "" then p[3] else p[2],
                artist = if p[4] and p[4] ~= "" then p[4] else nil,
                seconds = tonumber(p[5] or ""), order = tonumber(p[6] or ""),
                out = string.find(flags, "o", 1, true) ~= nil, fresh = string.find(flags, "f", 1, true) ~= nil,
            })
        end
    end
    return lib
end

-- The switches start as resource.toml says, then as you last left them (kept in the mod's storage).
local function remembered(key: string, fallback: boolean): boolean
    local ok, v = pcall(function()
        return storage.get(key)
    end)
    if ok and type(v) == "boolean" then
        return v
    end
    return fallback
end

local function remember(key: string, v: boolean)
    pcall(function()
        storage.set(key, v)
    end)
end

-- How the lists are sorted (kept in storage as "sort"): "title" (A to Z, numbers in number order: 2 before 10),
-- "artist" (then the title; songs without an artist last) or "folder", shown as Custom Order (the order of the files
-- in your songs folder: rename them with 1, 2, 3... in front for your own order; the game's songs in the game's
-- order). Custom order needs a song list from Update Custom Music with each song's place (`order`).
-- "mine" (Custom Order) is the order you put the songs in with edit mode (kept in storage as "song_order"). (The songs
-- folder's order, "folder", isn't one of the choices any more: a sort left on it is A - Z.)
local SORTS = { "title", "artist", "mine" }
local SORT_NAMES = { title = "A - Z", artist = "Artist", mine = "Custom Order" }
local sortBy = "title"
do
    local ok, v = pcall(function()
        return storage.get("sort")
    end)
    if ok and SORT_NAMES[v] then
        sortBy = v
    end
end

-- Lower case with each run of digits padded to 10 places, so text compares in number order.
local natural: { [string]: string } = {}
local function sortKey(s: string): string
    local k = natural[s]
    if k == nil then
        k = string.gsub(string.lower(s), "%d+", function(d)
            return string.rep("0", math.max(10 - #d, 0)) .. d
        end)
        natural[s] = k
    end
    return k
end

local function byTitle(a: Song, b: Song): boolean
    local ta, tb = sortKey(a.title), sortKey(b.title)
    if ta ~= tb then
        return ta < tb
    end
    return sortKey(a.artist or "") < sortKey(b.artist or "")
end

local function byArtist(a: Song, b: Song): boolean
    if (a.artist == nil) ~= (b.artist == nil) then
        return a.artist ~= nil
    end
    local aa, ab = sortKey(a.artist or ""), sortKey(b.artist or "")
    if aa ~= ab then
        return aa < ab
    end
    return byTitle(a, b)
end

local function byFolder(a: Song, b: Song): boolean
    local oa, ob = a.order or math.huge, b.order or math.huge
    if oa ~= ob then
        return oa < ob
    end
    return byTitle(a, b)
end

-- Custom Order: the songs' keys in the order you put them in (edit mode in the Songs tab); songs not in it go after.
local songOrder: { string } = {}
local orderPos: { [string]: number } = {}
do
    local ok, v = pcall(function()
        return storage.get("song_order")
    end)
    if ok and type(v) == "string" then
        for k in string.gmatch(v, "[^\n]+") do
            if not orderPos[k] then
                table.insert(songOrder, k)
                orderPos[k] = #songOrder
            end
        end
    end
end

local function byMine(a: Song, b: Song): boolean
    local oa, ob = orderPos[a.key] or math.huge, orderPos[b.key] or math.huge
    if oa ~= ob then
        return oa < ob
    end
    return byTitle(a, b)
end

-- Whether the song list has each song's place in your folder (an older one, from before this sort, has none).
local hasOrder = false
local function findOrder()
    hasOrder = false
    for _, s in ipairs(allMine) do
        if s.order ~= nil then
            hasOrder = true
            break
        end
    end
end
findOrder()

local function sortSongs()
    local by = if sortBy == "artist" then byArtist elseif sortBy == "folder" then byFolder
        elseif sortBy == "mine" then byMine else byTitle
    table.sort(allMine, by)
    table.sort(allTheirs, by)
end
sortSongs()

-- Removed songs: kept in the mod's storage as one string of keys, one per line ("removed"). Update Custom Music
-- reads it and leaves your removed songs out of the game; your files in your songs folder are never touched.
local removed: { [string]: boolean } = {}
do
    local ok, v = pcall(function()
        return storage.get("removed")
    end)
    if ok and type(v) == "string" then
        for k in string.gmatch(v, "[^\n]+") do
            removed[k] = true
        end
    end
end

local function saveRemoved()
    local list = {}
    for k in pairs(removed) do
        table.insert(list, k)
    end
    table.sort(list)
    pcall(function()
        storage.set("removed", table.concat(list, "\n"))
    end)
end

-- Songs deleted for good (on the Removed songs page): kept in storage as "deleted", one key per line. They stay
-- removed and out of every list; Update Custom Music moves your song's file to the Recycle Bin.
local deleted: { [string]: boolean } = {}
do
    local ok, v = pcall(function()
        return storage.get("deleted")
    end)
    if ok and type(v) == "string" then
        for k in string.gmatch(v, "[^\n]+") do
            deleted[k] = true
        end
    end
end

local function saveDeleted()
    local list = {}
    for k in pairs(deleted) do
        table.insert(list, k)
    end
    table.sort(list)
    pcall(function()
        storage.set("deleted", table.concat(list, "\n"))
    end)
end

-- A song Update Custom Music found again after it was deleted (a new file of the same name): a song like any other.
local function takeFresh()
    local changed = false
    for _, s in ipairs(allMine) do
        if s.fresh and (deleted[s.key] or removed[s.key]) then
            deleted[s.key], removed[s.key] = nil, nil
            changed = true
        end
    end
    if changed then
        saveDeleted()
        saveRemoved()
    end
end
takeFresh()

-- The songs in the player: all of them but the removed ones.
local mine: { Song } = {}
local theirs: { Song } = {}
local gone: { Song } = {}
local function sift()
    mine, theirs, gone = {}, {}, {}
    for _, s in ipairs(allMine) do
        if not deleted[s.key] then
            table.insert(if removed[s.key] or s.out then gone else mine, s)
        end
    end
    for _, s in ipairs(allTheirs) do
        if not deleted[s.key] then
            table.insert(if removed[s.key] then gone else theirs, s)
        end
    end
end
sift()

local gameSoundtrack = remembered("game_soundtrack", setting("game_soundtrack", true) ~= false)
-- Your next song starts when one of yours ends (always: there's no switch for it).
local chainSongs = true
-- Continuous: the song playing keeps playing through the menus and the runs (picked up where it was, in the list or the
-- playlist it was playing from). It and Event playlists can't both be on (an event playlist changes the song in its
-- runs): switching one on switches the other off.
local continuous = remembered("continuous", setting("continuous", false) == true)
-- The "now playing" pop-up while riding (always shown in the menus).
local popupsInRun = remembered("popups_in_run", setting("popups_in_run", true) ~= false)
-- Event playlists: in a RACE IT! / TRICK IT! / SURVIVE IT! run, that playlist plays (when it has songs); back in the
-- menus, the song from before the run carries on where it was.
local eventMusic = remembered("event_playlists", setting("event_playlists", true) ~= false)
if continuous and eventMusic then
    eventMusic = false
end

-- The player's mode button: "order" (the list's order), "shuffle" (NEXT and the next song are random), "repeat"
-- (a song of yours starts again when it ends). Kept in storage as "play_mode".
local MODES = { "order", "shuffle", "repeat" }
local MODE_NAMES = { order = "IN ORDER", shuffle = "SHUFFLE", ["repeat"] = "REPEAT" }
local mode = "shuffle"
do
    local ok, v = pcall(function()
        return storage.get("play_mode")
    end)
    if ok and MODE_NAMES[v] then
        mode = v
    elseif not remembered("shuffle", setting("shuffle", true) ~= false) then
        mode = "order"
    end
end

-- Typing in the search box: the game build passes on the letters with typing-keys.patch (bindKey takes "a" then).
local canType = false
do
    local noop = function() end
    local ok, bound = pcall(bindKey, "a", "down", noop)
    canType = ok and bound ~= false
    if canType then
        pcall(unbindKey, "a", "down", noop)
    end
end

-- When the player takes over the music next (after a ride starts or ends, or the game's start).
local takeOverAt: number? = nil

-- Menu music on: the game's own music in the menus. Off: your songs play there instead.
-- (The old "menu_music" switch meant the other way round: your songs in the menus.)
local gameMenuMusic
do
    local ok, v = pcall(function()
        return storage.get("game_menu_music")
    end)
    if ok and type(v) == "boolean" then
        gameMenuMusic = v
    else
        gameMenuMusic = not remembered("menu_music", setting("menu_music", true) ~= false)
    end
end

-- While Menu music is off, the game's own menu music is switched off entirely (needs a game build with
-- musicPlayer("menuMusic")): none of it plays in the menus, not even for a moment between your songs.
local function applyMenuMusic()
    if fullPlayer then
        pcall(musicPlayer, "menuMusic", if gameMenuMusic then "on" else "off")
    end
end
applyMenuMusic()

-- This mod's card stands in for the game's own song notification (in the menus and in a run): the game posts none
-- while it runs (needs the Enhanced Menus game update's music.hideGameCard).
if music and (music :: any).hideGameCard then
    pcall((music :: any).hideGameCard, true)
end

-- The music's level (0 to 1), on top of the game's own music volume. Needs music-volume.patch (musicVolume).
local hasVolume = musicVolume ~= nil
local volume = 1
do
    local ok, v = pcall(function()
        return storage.get("player_volume")
    end)
    if ok and type(v) == "number" then
        volume = math.clamp(v, 0, 1)
    else
        local s = tonumber(setting("volume", 100))
        volume = if s then math.clamp(s / 100, 0, 1) else 1
    end
end

local function setVolume(v: number)
    volume = math.clamp(v, 0, 1)
    if hasVolume then
        pcall(musicVolume, volume)
    end
    pcall(function()
        storage.set("player_volume", volume)
    end)
end
if hasVolume then
    pcall(musicVolume, volume)
end

local function riding(): boolean
    return Compat.riding()
end

-- Favourites and playlists ------------------------------------------------------------------------------------------

-- Every song by its key (the removed ones too: a playlist keeps them, and they come back with the song).
local byKey: { [string]: Song } = {}
local function keySongs()
    table.clear(byKey)
    for _, s in ipairs(allMine) do
        byKey[s.key] = s
    end
    for _, s in ipairs(allTheirs) do
        byKey[s.key] = s
    end
end
keySongs()

-- Whether the game follows your songs folder (getCustomMusic: songs added, removed or renamed there come in by
-- themselves, and removing or putting back a song takes effect in the game in a moment).
local function following(): boolean
    if getCustomMusic == nil then
        return false
    end
    local ok, cm = pcall(getCustomMusic)
    return ok and cm ~= nil and (cm.state == "watching" or cm.state == "updating")
end

-- A song the player has now: not removed, in the game, and (the game's) with its soundtrack on.
local function listed(song: Song): boolean
    if removed[song.key] then
        return false
    end
    if song.mine then
        return not song.out
    end
    return gameSoundtrack
end

-- Favourites: keys, the newest first, kept in storage as one per line ("favorites"). They're the Favorites playlist (its
-- tab beside Songs while there's one), and each has a pink heart in the lists.
local favorites: { string } = {}
local favSet: { [string]: boolean } = {}
do
    local ok, v = pcall(function()
        return storage.get("favorites")
    end)
    if ok and type(v) == "string" then
        for k in string.gmatch(v, "[^\n]+") do
            if not favSet[k] then
                favSet[k] = true
                table.insert(favorites, k)
            end
        end
    end
end

local function saveFavorites()
    pcall(function()
        storage.set("favorites", table.concat(favorites, "\n"))
    end)
end

local function isFavorite(song: Song): boolean
    return favSet[song.key] == true
end

-- Playlists: { name, keys } in the order they were made, kept in storage as one per line ("playlists"): the name, then
-- its songs' keys, all split by tabs.
type Playlist = { name: string, keys: { string }, event: string? }
local playlists: { Playlist } = {}
do
    local ok, v = pcall(function()
        return storage.get("playlists")
    end)
    if ok and type(v) == "string" then
        for line in string.gmatch(v, "[^\n]+") do
            local parts = string.split(line, "\t")
            local name = parts[1]
            if name and name ~= "" then
                local pl: Playlist = { name = name, keys = {} }
                for i = 2, #parts do
                    if parts[i] ~= "" then
                        table.insert(pl.keys, parts[i])
                    end
                end
                table.insert(playlists, pl)
            end
        end
    end
end

-- The built-in playlists, one per kind of event (`event`: what getInstance's mode starts with). They can't be renamed or
-- deleted; with Event playlists on, an event's one plays during its runs. Kept in storage as "event_playlists": the
-- event, then its songs' keys, split by tabs, one per line.
local eventLists: { Playlist } = {
    { name = "RACE IT!", keys = {}, event = "race" },
    { name = "TRICK IT!", keys = {}, event = "trick" },
    { name = "SURVIVE IT!", keys = {}, event = "survive" },
}
do
    local ok, v = pcall(function()
        return storage.get("event_playlists")
    end)
    if ok and type(v) == "string" then
        for line in string.gmatch(v, "[^\n]+") do
            local parts = string.split(line, "\t")
            for _, pl in ipairs(eventLists) do
                if pl.event == parts[1] then
                    for i = 2, #parts do
                        if parts[i] ~= "" then
                            table.insert(pl.keys, parts[i])
                        end
                    end
                end
            end
        end
    end
end

-- Event playlists deleted (in edit mode): gone until Event playlists is switched off and on again (they come back
-- empty). Kept in storage as "event_deleted", one event per line.
local eventDeleted: { [string]: boolean } = {}
do
    local ok, v = pcall(function()
        return storage.get("event_deleted")
    end)
    if ok and type(v) == "string" then
        for k in string.gmatch(v, "[^\n]+") do
            eventDeleted[k] = true
        end
    end
end

local function saveEventDeleted()
    local list = {}
    for k in pairs(eventDeleted) do
        table.insert(list, k)
    end
    pcall(function()
        storage.set("event_deleted", table.concat(list, "\n"))
    end)
end

-- The event playlists shown: none while Event playlists is off (their songs are kept), and not the deleted ones.
local function shownEvents(): { Playlist }
    local out = {}
    if eventMusic then
        for _, pl in ipairs(eventLists) do
            if not eventDeleted[pl.event :: string] then
                table.insert(out, pl)
            end
        end
    end
    return out
end

local function savePlaylists()
    local lines = {}
    for _, pl in ipairs(playlists) do
        local parts = { pl.name }
        for _, k in ipairs(pl.keys) do
            table.insert(parts, k)
        end
        table.insert(lines, table.concat(parts, "\t"))
    end
    local events = {}
    for _, pl in ipairs(eventLists) do
        local parts = { pl.event :: string }
        for _, k in ipairs(pl.keys) do
            table.insert(parts, k)
        end
        table.insert(events, table.concat(parts, "\t"))
    end
    pcall(function()
        storage.set("playlists", table.concat(lines, "\n"))
        storage.set("event_playlists", table.concat(events, "\n"))
    end)
end

-- The Favorites playlist: the favourites (`favorites` itself: its order is theirs), its tab there while it has a song the
-- player has. It can't be renamed or deleted; taking a song out of it unfavorites it.
local favList: Playlist = { name = "Favorites", keys = favorites, fav = true } :: any
local function favShown(): boolean
    for _, k in ipairs(favorites) do
        local song = byKey[k]
        if song and listed(song) then
            return true
        end
    end
    return false
end
-- The tabs before your playlists': Songs, and Favorites while it's there.
local function firstTabs(): number
    return if favShown() then 2 else 1
end

local function playlistNamed(name: string?): Playlist?
    if name then
        if name == favList.name then
            return favList
        end
        for _, pl in ipairs(playlists) do
            if pl.name == name then
                return pl
            end
        end
        for _, pl in ipairs(shownEvents()) do
            if pl.name == name then
                return pl
            end
        end
    end
    return nil
end

-- What the songs list's tab `tab` shows: "songs" (1), Favorites (while it's there), a playlist of yours, "folder"
-- (+ New), then the event ones.
local function tabOf(tab: number): any
    if tab <= 1 then
        return "songs"
    end
    local f = firstTabs()
    if f == 2 and tab == 2 then
        return favList
    end
    local n = #playlists
    if tab <= n + f then
        return playlists[tab - f]
    elseif tab == n + f + 1 then
        return "folder"
    end
    return shownEvents()[tab - n - f - 1] or "songs"
end

-- The tab of your playlist `i`.
local function playlistTab(i: number): number
    return i + firstTabs()
end

-- A playlist's songs the player has now, in its order.
local function playlistSongs(pl: Playlist): { Song }
    local out = {}
    for _, k in ipairs(pl.keys) do
        local song = byKey[k]
        if song and listed(song) then
            table.insert(out, song)
        end
    end
    return out
end

-- The playlist the playing song was picked from (NEXT and PREVIOUS stay in it), or nil for all songs.
local playingFrom: string? = nil

-- The songs NEXT and PREVIOUS go through: a playlist's, when the song was picked from one; else yours, then the
-- game's while its soundtrack is on.
local function queue(): { Song }
    local pl = playlistNamed(playingFrom)
    if pl then
        local q = playlistSongs(pl)
        if #q > 0 then
            return q
        end
    end
    if not gameSoundtrack then
        return mine
    end
    local q = table.clone(mine)
    for _, s in ipairs(theirs) do
        table.insert(q, s)
    end
    return q
end

-- The player ---------------------------------------------------------------------------------------------------------

local state: "stopped" | "playing" | "paused" = "stopped"
local current: Song? = nil
local startedAt = 0 -- os.clock() when the song started
local pausedAt = 0
local pausedFor = 0 -- seconds spent paused in this song
local history: { Song } = {}
-- The game's pause menu up in a run: the game holds the music (from a moment after it opens: GAME_HOLD_AFTER), so
-- the song's time stands still meanwhile; when it began (or the song last started or moved), nil when not.
local heldSince: number? = nil
local GAME_HOLD_AFTER = 0.5

local function elapsed(): number
    if state == "stopped" or not current then
        return 0
    end
    -- (v3.1: the game's own clock of the song, and its length once it's playing)
    local st = Compat.song()
    if st and st.id == current.id then
        if st.length and st.length > 0 then
            current.seconds = st.length
        end
        return st.position
    end
    local now = if state == "paused" then pausedAt else os.clock()
    if state == "playing" and heldSince then
        now = math.min(now, heldSince)
    end
    return math.max(now - startedAt - pausedFor, 0)
end

-- The game held the music (its pause menu) or let it go: the time it was held counted as paused.
local function gameHold(on: boolean)
    local now = os.clock()
    if on and not heldSince then
        heldSince = now + GAME_HOLD_AFTER
    elseif not on and heldSince then
        if state == "playing" then
            pausedFor += math.max(now - heldSince, 0)
        end
        heldSince = nil
    end
end

-- The song started, moved or paused while the game holds the music: the hold counted from now.
local function rebaseHold()
    if heldSince then
        local now = os.clock()
        if state == "playing" then
            pausedFor += math.max(now - heldSince, 0)
        end
        heldSince = math.max(heldSince, now)
    end
end

local function warn(m, text: string)
    if m then
        m:warn(text)
    else
        print("custom-music: " .. text) -- (in the game log)
    end
end

local function canPlayHere(m): boolean
    if riding() or fullPlayer then
        return true
    end
    warn(m, "Start a ride first (playing in the menus needs music-player.patch in the game build)")
    return false
end

local nowPlaying: { song: Song, at: number }? = nil

-- Shuffle: a deck per list (the songs list, or a playlist), each song once before any comes round again; a new deck's
-- songs heard lately at its end (the longest ago first), so a song isn't heard again soon after. The songs heard lately
-- are kept in storage ("shuffle_recent", their keys, the latest first), so it holds from one session to the next.
local RECENT_KEPT = 60
-- (a new order each session: the random numbers seeded from the time)
pcall(function()
    math.randomseed(math.floor((if os.time then os.time() else 0) + os.clock() * 1000003) % 2147483647)
end)
local recentKeys: { string } = {}
do
    local ok, v = pcall(function()
        return storage.get("shuffle_recent")
    end)
    if ok and type(v) == "string" then
        for k in string.gmatch(v, "[^\n]+") do
            if #recentKeys < RECENT_KEPT then
                table.insert(recentKeys, k)
            end
        end
    end
end
local recentSaveAt: number? = nil

-- The decks: by list (playingFrom, "" for the songs list): the songs still to come, in order, and the ones dealt.
local decks: { [string]: { left: { string }, dealt: { [string]: boolean } } } = {}

-- A song heard (started, picked or dealt): first among the songs heard lately (saved a moment later, not at each song),
-- and dealt in every deck it's still to come in (a song picked from the list isn't dealt again this time round).
local function heard(song: Song)
    for _, deck in pairs(decks) do
        local at = table.find(deck.left, song.key)
        if at then
            table.remove(deck.left, at)
            deck.dealt[song.key] = true
        end
    end
    local i = table.find(recentKeys, song.key)
    if i then
        table.remove(recentKeys, i)
    end
    table.insert(recentKeys, 1, song.key)
    if #recentKeys > RECENT_KEPT then
        table.remove(recentKeys)
    end
    recentSaveAt = os.clock() + 5
end

local function saveRecent(now: number)
    if recentSaveAt and now >= recentSaveAt then
        recentSaveAt = nil
        pcall(function()
            storage.set("shuffle_recent", table.concat(recentKeys, "\n"))
        end)
    end
end

-- A new deck of `q`'s songs: shuffled, then the ones heard lately moved to its end (the longest ago first among them).
-- How many count as lately: up to half the list (so a short playlist still shuffles), at most RECENT_KEPT.
local function newDeck(q: { Song }): { string }
    local keys = {}
    for _, s in ipairs(q) do
        table.insert(keys, s.key)
    end
    for i = #keys, 2, -1 do
        local j = math.random(1, i)
        keys[i], keys[j] = keys[j], keys[i]
    end
    local lately = math.min(math.floor(#keys / 2), RECENT_KEPT)
    local age: { [string]: number } = {}
    for i = 1, math.min(lately, #recentKeys) do
        age[recentKeys[i]] = i -- (1: the latest)
    end
    local fresh, old = {}, {}
    for _, k in ipairs(keys) do
        table.insert(if age[k] then old else fresh, k)
    end
    table.sort(old, function(a, b)
        return age[a] > age[b] -- (heard longest ago first)
    end)
    for _, k in ipairs(old) do
        table.insert(fresh, k)
    end
    return fresh
end

local function shuffleNext(q: { Song }): Song?
    local inQ: { [string]: Song } = {}
    for _, s in ipairs(q) do
        inQ[s.key] = s
    end
    local id = playingFrom or ""
    local deck = decks[id]
    if deck then
        -- (songs added to the list since the deck was dealt: put in it at random places still to come)
        local inDeck = {}
        for _, k in ipairs(deck.left) do
            inDeck[k] = true
        end
        for _, s in ipairs(q) do
            if not inDeck[s.key] and not deck.dealt[s.key] then
                table.insert(deck.left, math.random(1, #deck.left + 1), s.key)
            end
        end
    end
    for _ = 1, 2 do
        if not deck or #deck.left == 0 then
            deck = { left = newDeck(q), dealt = {} }
            decks[id] = deck
        end
        local playing: string? = nil
        while #deck.left > 0 do
            local k = table.remove(deck.left, 1)
            local song = inQ[k]
            if song and current and song.id == current.id then
                playing = k -- (the song playing: not next, but kept for later in the deck)
            elseif song then
                deck.dealt[k] = true
                if playing then
                    table.insert(deck.left, playing)
                end
                return song
            end
        end
        if playing then
            table.insert(deck.left, playing)
            if #deck.left == 1 then
                deck.left = {} -- (nothing else left in it: a new deck)
            end
        end
    end
    return nil
end

-- `from`: seconds into the song to start it (a song of yours carried on from where it was: its stream opened there, not
-- moved after it starts); `fade`: seconds it fades in over (a song taking over as a ride starts or ends).
-- Other music apps ---------------------------------------------------------------------------------------------------
-- (the Enhanced Menus game update's media.*: a browser or music app making sound: Spotify, Qobuz, YouTube in a
-- browser...) With Music Apps switched on, an app starting to play takes the player over ("app mode"): your song
-- pauses, the player shows the app's song and its buttons work the app, the pop-up shows its songs, and its sound
-- comes through the game (media.listen: the game's music volume and filters on it, the game's own music faded out
-- under it, in the menus and in runs; your songs don't start by themselves meanwhile). Picking one of your songs, or
-- switching Music Apps off, takes the player back (and pauses the app).
local hasApps = type(media) == "table" and (media :: any).getState ~= nil
local hasListen = hasApps and (media :: any).listen ~= nil
local appsOn = remembered("apps_enabled", false) -- Music Apps (the switch)
local app: any = nil -- media.getState() as of this frame (nil: none, or off)
local appMode = false
local appWasPlaying = false
local appSongKey: string? = nil
local appQuieted = false
local appListening: number? = nil -- the volume the app's sound comes through the game at (nil: it doesn't)

local APP_NAMES = {
    spotify = "Spotify", qobuz = "Qobuz", chrome = "Chrome", msedge = "Edge", firefox = "Firefox", opera = "Opera",
    brave = "Brave", vivaldi = "Vivaldi", tidal = "TIDAL", deezer = "Deezer", applemusic = "Apple Music",
    itunes = "iTunes", zunemusic = "Media Player", vlc = "VLC", foobar2000 = "foobar2000", aimp = "AIMP",
    musicbee = "MusicBee", winamp = "Winamp", amazonmusic = "Amazon Music", youtubemusic = "YouTube Music",
    soundcloud = "SoundCloud", discord = "Discord",
}

-- The app's name from the system's id for it ("Spotify.exe", "Chrome", "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic").
local function appName(id: string?): string
    if not id or id == "" then
        return "Another app"
    end
    local base = id:match("([^\\/]+)$") or id
    base = base:gsub("%.exe$", ""):gsub("!.*$", ""):gsub("_.*$", "")
    local key = base:lower():gsub("[^%w]", "")
    for k, name in APP_NAMES do
        if key == k or key:find(k, 1, true) then
            return name
        end
    end
    local last = base:match("([^%.]+)$") or base
    return (last:gsub("^%l", string.upper))
end

local function appPlaying(): boolean
    return app ~= nil and app.playing == true
end

-- A press of the app's controls ("play", "pause", "toggle", "next", "previous").
local function appPress(action: string): boolean
    if not hasApps then
        return false
    end
    local ok, done = pcall((media :: any).control, action)
    return ok and done == true
end

local leaveApp: (boolean) -> ()
local enterApp: () -> ()

-- The engine's side of app mode: the game's own music quiet, and the app's sound through the game at the player's
-- volume, while it lasts.
local function appSync()
    if not hasApps then
        return
    end
    if appMode ~= appQuieted then
        appQuieted = appMode
        pcall((music :: any).quietGame, appMode)
    end
    local want = if appMode and hasListen then volume else nil
    if want ~= appListening then
        appListening = want
        pcall((media :: any).listen, want ~= nil, want or 1)
    end
end

local function start(m, song: Song?, remember: boolean?, from: number?, fade: number?): boolean
    if not song then
        warn(m, "No songs to play")
        return false
    end
    if not canPlayHere(m) then
        return false
    end
    -- A music app has the player: your song only on your own pick (which pauses the app); not by itself.
    if appMode then
        if m == nil then
            return false
        end
        leaveApp(true)
    end
    local ok, err
    from = if from and song.mine and fullPlayer and from > 1 and from < (song.seconds or 0) - 1 then from else nil
    if fullPlayer then
        if fade and fade > 0 then
            ok, err = pcall(musicPlayer, "play", song.id, string.format("%.2f", from or 0), string.format("%.2f", fade))
        elseif from then
            ok, err = pcall(musicPlayer, "play", song.id, string.format("%.2f", from))
        else
            ok, err = pcall(musicPlayer, "play", song.id)
        end
    else
        ok, err = pcall(playMusic, song.id)
    end
    if not ok then
        warn(m, tostring(err))
        return false
    end
    if remember ~= false and current and current.id ~= song.id then
        table.insert(history, current)
        if #history > 50 then
            table.remove(history, 1)
        end
    end
    if not current or current.id ~= song.id or state == "stopped" then
        nowPlaying = { song = song, at = os.clock() } -- the "now playing" pop-up
    end
    current, state = song, "playing"
    startedAt, pausedFor = os.clock() - (from or 0), 0
    if heldSince then
        heldSince = os.clock()
    end
    heard(song)
    if m then
        m:say("Playing " .. (if song.artist then song.artist .. " - " else "") .. song.title)
    end
    return true
end

local function indexOf(q: { Song }, song: Song?): number?
    if song then
        for i, s in ipairs(q) do
            if s.id == song.id then
                return i
            end
        end
    end
    return nil
end

local function nextSong(q: { Song }): Song?
    if #q == 0 then
        return nil
    end
    if mode == "shuffle" and #q > 1 then
        return shuffleNext(q) or q[math.random(1, #q)]
    end
    local i = indexOf(q, current) or 0
    return q[(i % #q) + 1]
end

local function prevSong(q: { Song }): Song?
    if #history > 0 then
        return table.remove(history)
    end
    if #q == 0 then
        return nil
    end
    local i = indexOf(q, current) or 1
    return q[((i - 2) % #q) + 1]
end

local function pause(m)
    if not fullPlayer then
        warn(m, "Pause needs music-player.patch in the game build")
        return
    end
    rebaseHold()
    if state == "playing" then
        musicPlayer("pause")
        state, pausedAt = "paused", os.clock()
    elseif state == "paused" then
        musicPlayer("resume")
        pausedFor += os.clock() - pausedAt
        state = "playing"
    end
end

local function stop(m)
    if not fullPlayer then
        warn(m, "Stop needs music-player.patch in the game build")
        return
    end
    musicPlayer("stop")
    state = "stopped"
    if m then
        m:say("Stopped")
    end
end

-- The player taken back from the app (`pauseIt`: the app paused too).
leaveApp = function(pauseIt: boolean)
    if not appMode then
        return
    end
    if pauseIt and appPlaying() then
        appPress("pause")
    end
    appMode = false
    appSync()
    menu:refresh()
end

-- The app takes the player: your song paused.
enterApp = function()
    if appMode then
        return
    end
    appMode = true
    appSongKey = nil
    if state == "playing" then
        pause(nil)
    end
    takeOverAt = nil
    appSync()
    menu:refresh()
end

-- Moves the playing song to `secs` in (a song of yours; the game build needs mouse-and-seek.patch).
local function seekTo(m, secs: number)
    if appMode and app then
        if app.canSeek and (app.length or 0) > 0 then
            pcall((media :: any).seek, math.clamp(secs, 0, app.length))
        else
            warn(m, appName(app.app) .. " can't be moved through from here")
        end
        return
    end
    if not current or state == "stopped" then
        return
    end
    if not current.mine then
        warn(m, "Only your own songs can be moved through")
        return
    end
    if not fullPlayer then
        warn(m, "Moving through a song needs music-player.patch in the game build")
        return
    end
    secs = math.clamp(secs, 0, math.max((current.seconds or 0) - 1, 0))
    local ok, err = pcall(musicPlayer, "seek", string.format("%.2f", secs))
    if not ok then
        warn(m, if string.find(tostring(err), "seek", 1, true)
            then "Moving through a song needs mouse-and-seek.patch in the game build"
            else tostring(err))
        return
    end
    local now = os.clock()
    startedAt, pausedFor = now - secs, 0
    if state == "paused" then
        pausedAt = now
    end
    if heldSince then
        heldSince = now
    end
end

-- The length of what the player shows: your song's, or the other app's.
local function songLength(): number?
    if appMode and app then
        return if (app.length or 0) > 0 then app.length else nil
    end
    return current and current.seconds
end

local function playPause(m)
    if appMode and app then
        appPress("toggle")
        return
    end
    if state == "stopped" then
        start(m, current or nextSong(queue()), false)
    else
        pause(m)
    end
end

local function previous(m)
    if appMode and app then
        appPress("previous")
        return
    end
    if current and elapsed() > 3 then
        start(m, current, false) -- a few seconds in: back to the start of the song
    else
        start(m, prevSong(queue()), false)
    end
end

local function skip(m)
    if appMode and app then
        appPress("next")
        return
    end
    start(m, nextSong(queue()))
end

-- Starts a song of `q` on its own (the menus' music, the next song...): when one can't play (the game left it out),
-- the next is tried, a few at most.
local function startAny(q: { Song }, first: Song?, fade: number?): boolean
    if appMode then
        return false -- (a music app has the player)
    end
    local song = first or nextSong(q)
    for _ = 1, 8 do
        if not song then
            return false
        end
        if start(nil, song, nil, nil, fade) then
            return true
        end
        current = song -- (so the next pick moves on from it)
        song = nextSong(q)
    end
    return false
end

local pendingRemove: string? = nil

-- Deletes a song for good: out of the player, its favourite and every playlist; your song's own file is deleted
-- from the songs folder (the game's songs only leave the player).
local function wipeSong(song: Song)
    if song.mine then
        -- (v3.1: the game's copy in the songs folder is removed: a song added again later is a new one)
        Compat.deleteSong(song.id)
        removed[song.key] = nil
    else
        deleted[song.key] = true
        removed[song.key] = true
    end
    saveDeleted()
    saveRemoved()
    if favSet[song.key] then
        favSet[song.key] = nil
        local i = table.find(favorites, song.key)
        if i then
            table.remove(favorites, i)
        end
        saveFavorites()
    end
    for _, list in ipairs({ playlists, eventLists }) do
        for _, pl in ipairs(list) do
            local i = table.find(pl.keys, song.key)
            while i do
                table.remove(pl.keys, i)
                i = table.find(pl.keys, song.key)
            end
        end
    end
    savePlaylists()
end

local function label(song: Song): string
    return (if song.artist then song.artist .. " - " else "") .. song.title
end

-- Takes a song out of the player (no asking: the DEL key asks first, the options' "Delete from the list" is picked).
local function removeNow(m, song: Song)
    pendingRemove = nil
    if song.mine then
        -- (a song of yours is deleted for good, its file too: no Removed songs page to fill)
        wipeSong(song)
    else
        removed[song.key] = true
        saveRemoved()
    end
    sift()
    for i = #history, 1, -1 do
        if history[i].key == song.key then
            table.remove(history, i)
        end
    end
    local wasPlaying = current and current.key == song.key and state ~= "stopped"
    m:refresh()
    if wasPlaying then
        local q = queue()
        if not start(m, nextSong(q), false) and fullPlayer then
            stop(nil)
        end
    end
    m:say(if song.mine then "Deleted " .. label(song) .. " from the songs folder"
        else "Removed " .. label(song) .. " from the player")
end

-- Deleting a song (DEL, or its options): a box asks first.
local function removeSong(m, song: Song)
    m:confirm("Delete this song?", label(song), "DELETE", function(mm)
        removeNow(mm, song)
    end)
end

local function restoreSong(m, song: Song)
    if not removed[song.key] then
        m:say(if following() then label(song) .. " comes back in a moment"
            else "Run Update Custom Music and restart the game to hear " .. label(song) .. " again")
        return
    end
    removed[song.key] = nil
    saveRemoved()
    sift()
    m:refresh()
    if song.out and following() then
        m:say("Put back " .. label(song) .. " (back in the game in a moment)")
    elseif song.out then
        m:say("Put back: run Update Custom Music and restart the game to add " .. label(song) .. " again", nil, 6)
    else
        m:say("Put back " .. label(song))
    end
end

-- A song's options and the playlists ---------------------------------------------------------------------------------

-- The songs list kept on its tab while the Favorites tab comes or goes (the tabs after it move along one).
local function keepTab(m, had: boolean)
    local now = favShown()
    if had == now then
        return
    end
    local page = m:current()
    local list = page and page.side
    if list and list.tab and list.tab >= 2 then
        list.tab = math.max(list.tab + (if now then 1 else -1), 1)
    end
end

local function toggleFavorite(m, song: Song)
    local had = favShown()
    if isFavorite(song) then
        favSet[song.key] = nil
        local i = table.find(favorites, song.key)
        if i then
            table.remove(favorites, i)
        end
        saveFavorites()
        if playingFrom == favList.name and not favShown() then
            playingFrom = nil
        end
        keepTab(m, had)
        m:refresh()
        m:say("Took " .. label(song) .. " out of your favorites")
    else
        favSet[song.key] = true
        table.insert(favorites, 1, song.key)
        saveFavorites()
        keepTab(m, had)
        m:refresh()
        m:say("Favorited " .. label(song) .. " (it's in your Favorites playlist)")
    end
end

-- A name no playlist has: "Playlist 1", "Playlist 2"... (or `name`, then "name 2"...).
local function freeName(name: string?): string
    if name then
        if not playlistNamed(name) then
            return name
        end
        local n = 2
        while playlistNamed(name .. " " .. n) do
            n += 1
        end
        return name .. " " .. n
    end
    local n = #playlists + 1
    while playlistNamed("Playlist " .. n) do
        n += 1
    end
    return "Playlist " .. n
end

-- The playlist a song was last added to (kept in storage as "last_playlist"): first in the add-to-playlist list.
local lastPlaylist: string? = nil
do
    local ok, v = pcall(function()
        return storage.get("last_playlist")
    end)
    if ok and type(v) == "string" and v ~= "" then
        lastPlaylist = v
    end
end

local function usedPlaylist(pl: Playlist)
    lastPlaylist = pl.name
    pcall(function()
        storage.set("last_playlist", pl.name)
    end)
end

local function addTo(m, pl: Playlist, song: Song)
    usedPlaylist(pl)
    if table.find(pl.keys, song.key) then
        m:say(label(song) .. " is already in " .. pl.name, nil, 3)
        return
    end
    table.insert(pl.keys, song.key)
    savePlaylists()
    m:refresh()
    m:say("Added " .. label(song) .. " to " .. pl.name)
end

-- Asks for a name and makes a playlist (with `song` in it, when given). Its tab is in the songs list at once; made
-- empty (from the playlists tab), the list goes to it.
local function newPlaylist(m, song: Song?)
    local default = freeName(nil)
    m:ask(if song then "New playlist with this song" else "New playlist", default, function(mm, name)
        local pl: Playlist = { name = freeName(name), keys = {} }
        if song then
            table.insert(pl.keys, song.key)
        end
        table.insert(playlists, pl)
        if song then
            usedPlaylist(pl)
        end
        savePlaylists()
        mm:refresh()
        if song then
            mm:say("Made the playlist " .. pl.name .. " with " .. label(song))
        else
            mm:setTab(playlistTab(#playlists))
            mm:say("Made the playlist " .. pl.name .. ": add songs to it with " .. mm:keyName("context") .. " on a song")
        end
    end)
end

-- The second dropdown: every playlist to add `song` to (one it's in already is dimmed), and a new one.
local function addToPlaylistMenu(m, song: Song, anchor)
    local opts = {}
    -- The playlist last added to first, then the rest in their order.
    local order = table.clone(playlists)
    for _, pl in ipairs(shownEvents()) do
        table.insert(order, pl)
    end
    local last = playlistNamed(lastPlaylist)
    if last and #order > 1 and table.find(order, last) then
        table.remove(order, table.find(order, last) :: number)
        table.insert(order, 1, last)
    end
    for _, pl in ipairs(order) do
        local inIt = table.find(pl.keys, song.key) ~= nil
        table.insert(opts, {
            text = pl.name .. (if inIt then "  (in it)" else ""),
            dim = inIt,
            desc = if inIt then label(song) .. " is in " .. pl.name .. " already" else "Adds " .. label(song) .. " to " .. pl.name,
            run = function(mm)
                addTo(mm, pl, song)
            end,
        })
    end
    table.insert(opts, {
        text = "+ New playlist",
        desc = "Makes a playlist (you name it) with " .. label(song) .. " in it",
        run = function(mm)
            newPlaylist(mm, song)
        end,
    })
    m:dropdown(opts, anchor, "Add to playlist")
end

-- A song's options (Y, \ or a right click on it): `pl` is the playlist whose tab it's in (nil in the songs tab).
local function songOptions(m, song: Song, pl: Playlist?, anchor)
    local opts = {
        {
            text = "Add to playlist",
            more = true,
            desc = if #playlists > 0 then "Pick one of your playlists for it" else "No playlists yet: make one here",
            run = function(mm)
                addToPlaylistMenu(mm, song, nil)
            end,
        },
        {
            text = if isFavorite(song) then "Unfavorite" else "Favorite",
            icon = if isFavorite(song) then "heart_line" else "heart",
            desc = if isFavorite(song) then "Takes it out of your favorites" else "Puts it in your Favorites playlist, with a heart",
            run = function(mm)
                toggleFavorite(mm, song)
            end,
        },
    }
    if pl and (pl :: any).fav then
        -- (nothing more: in Favorites, Unfavorite above is what takes a song out)
    elseif pl then
        table.insert(opts, {
            text = "Remove from " .. pl.name,
            desc = "Takes it out of this playlist (it stays in the songs list)",
            run = function(mm)
                mm:confirm("Delete from " .. pl.name .. "?", label(song), "DELETE", function(m2)
                    local i = table.find(pl.keys, song.key)
                    if i then
                        table.remove(pl.keys, i)
                        savePlaylists()
                    end
                    m2:refresh()
                    m2:say("Took " .. label(song) .. " out of " .. pl.name)
                end)
            end,
        })
    elseif song.mine then
        -- (the game's songs aren't deleted from the songs list: Game soundtrack switches them on and off)
        table.insert(opts, {
            text = "Delete from the list",
            desc = "Deletes it for good: its file goes from the songs folder, and from every playlist",
            run = function(mm)
                removeSong(mm, song)
            end,
        })
    end
    m:dropdown(opts, anchor, label(song))
end

-- Deleting a playlist (its options, or edit mode's red X): a box asks first. Its songs stay.
local function deletePlaylist(m, pl: Playlist)
    m:confirm("Delete this playlist?", pl.name, "DELETE", function(mm)
        if pl.event then
            -- An event playlist: gone (emptied) until Event playlists is switched off and on again.
            eventDeleted[pl.event :: string] = true
            saveEventDeleted()
            pl.keys = {}
            savePlaylists()
        end
        local i = table.find(playlists, pl)
        if i then
            table.remove(playlists, i)
            savePlaylists()
        end
        if playingFrom == pl.name then
            playingFrom = nil
        end
        mm:refresh()
        mm:say("Deleted the playlist " .. pl.name)
    end)
end

-- A playlist's own options (in the playlists tab): play it, rename it, delete it.
local function playlistOptions(m, pl: Playlist, index: number)
    m:dropdown({
        {
            text = "Open",
            desc = "Shows its songs (its tab)",
            run = function(mm)
                mm:setTab(playlistTab(index))
            end,
        },
        {
            text = "Rename",
            desc = "Gives it another name",
            run = function(mm)
                mm:ask("Rename " .. pl.name, pl.name, function(m2, name)
                    if name ~= pl.name then
                        local old = pl.name
                        pl.name = freeName(name)
                        if playingFrom == old then
                            playingFrom = pl.name
                        end
                        if lastPlaylist == old then
                            usedPlaylist(pl)
                        end
                        savePlaylists()
                    end
                    m2:refresh()
                    m2:say("Renamed it " .. pl.name)
                end)
            end,
        },
        {
            text = "Delete playlist",
            desc = "Deletes the playlist (not its songs)",
            run = function(mm)
                deletePlaylist(mm, pl)
            end,
        },
    }, nil, pl.name)
end

-- The card ------------------------------------------------------------------------------------------------------------

local CONTROLS = "Player"
-- The card's rows in the main page: the song's position (its time bar), the buttons, and the volume slider left of
-- them. Up / down: the time bar, then the buttons or the volume, then the settings; left from the first button is the
-- volume, right from the volume the buttons.
local SEEK_AT, CONTROLS_AT, VOLUME_AT = 1, 2, 3
-- Where the card's buttons were drawn last frame (a dropdown opens under the playlist one).
local cardRects: { [string]: { x: number, y: number, w: number, h: number } } = {}
-- A step of the time bar (left / right while changing it), in seconds.
local SEEK_STEP = 5

-- A triangle pointing right (dir 1) or left (dir -1), drawn as thin slices.
local function triangle(x: number, y: number, w: number, h: number, dir: number, color: number)
    local step = math.max(1, math.floor(h / 14))
    local i = 0
    while i < h do
        local t = (i + step / 2) / h
        local width = w * (1 - math.abs(2 * t - 1))
        if width >= 1 then
            if dir > 0 then
                draw.rect(x, y + i, width, step, color)
            else
                draw.rect(x + w - width, y + i, width, step, color)
            end
        end
        i += step
    end
end

local function icon(kind: string, cx: number, cy: number, s: number, color: number)
    local h = s
    local w = s * 0.8
    if kind == "play" then
        triangle(cx - w / 2 + s * 0.08, cy - h / 2, w, h, 1, color)
    elseif kind == "pause" then
        local bw = s * 0.28
        draw.rect(cx - s * 0.36, cy - h / 2, bw, h, color)
        draw.rect(cx + s * 0.08, cy - h / 2, bw, h, color)
    elseif kind == "stop" then
        draw.rect(cx - s * 0.4, cy - s * 0.4, s * 0.8, s * 0.8, color)
    elseif kind == "prev" then
        local bw = math.max(s * 0.14, 2)
        draw.rect(cx - w / 2 - bw, cy - h / 2, bw, h, color)
        triangle(cx - w / 2 + bw * 0.5, cy - h / 2, w, h, -1, color)
    elseif kind == "next" then
        local bw = math.max(s * 0.14, 2)
        triangle(cx - w / 2 - bw * 0.5, cy - h / 2, w, h, 1, color)
        draw.rect(cx + w / 2, cy - h / 2, bw, h, color)
    end
end

local function clock(sec: number): string
    sec = math.max(math.floor(sec), 0)
    return string.format("%d:%02d", sec // 60, sec % 60)
end

-- A small outlined tag (SHUFFLE, YOUR SONG...), drawn leftward from its right edge `rx`; returns the x left of it.
local function chipLeft(ctx, text: string, rx: number, y: number, color: number): number
    local px = ctx.px
    local size = ctx.size(11)
    local w = ctx.textWidth(text, size) * 1.1 + px(14)
    local h = px(18)
    local x = rx - w
    draw.rect(x, y, w, 1, color)
    draw.rect(x, y + h - 1, w, 1, color)
    draw.rect(x, y, 1, h, color)
    draw.rect(x + w - 1, y, 1, h, color)
    draw.text(text, x + w / 2, y + (h - size) / 2, color, { size = size, align = "center" })
    return x - px(6)
end

-- Draws one of the player's icons (icons/*.png, a texture of this package), tinted; false when it can't be drawn.
local imagesOk = true
local function image(x: number, y: number, w: number, h: number, name: string, color: number): boolean
    if not imagesOk then
        return false
    end
    local ok, drawn = pcall(draw.image, x, y, w, h, package .. ":texture/" .. name, color)
    if not ok then
        imagesOk = false -- (no icons in this install: run Update Custom Music)
        print("custom-music: the player's icons can't be drawn (" .. tostring(drawn) .. "); run Update Custom Music")
        return false
    end
    return drawn ~= false
end

-- A soft round glow (icons/glow_round.png: a white disc's glow, the disc 1/2.2 of the picture), centred on cx, cy,
-- round a thing `d` across, tinted; nothing without the picture (it's not one of the icons the player needs).
local glowOk = true
local function glowRound(cx: number, cy: number, d: number, color: number)
    if not glowOk then
        return
    end
    local s = d * 2.2
    local ok, drawn = pcall(draw.image, cx - s / 2, cy - s / 2, s, s, package .. ":texture/glow_round", color)
    if not ok or drawn == false then
        glowOk = false
    end
end

-- The green the picked seek bar, volume and buttons are drawn in (the switches' on green), and their glow's.
local function pickedGreen(C): number
    return if C.switch and C.switch.on then C.switch.on else C.teal
end
local GLOW_GREEN = tocolor(0x80, 0xFF, 0xC8, 0xFF)
-- A pressed button's ring pulsing out (seconds).
local BUTTON_PULSE = 0.4

local function drawCard(ctx)
    local px, C = ctx.px, ctx.colors
    local x, y, w = ctx.x, ctx.y, ctx.w
    local left, right = x + px(22), x + w - px(22)

    -- Top line: what the player is doing, and its switches as tags on the right.
    local status = if state == "playing" then "NOW PLAYING" elseif state == "paused" then "PAUSED" else "STOPPED"
    if not fullPlayer and not riding() then
        status = "START A RIDE TO PLAY"
    end
    local inApp = appMode and app ~= nil
    if inApp then
        status = if app.playing then "NOW PLAYING" else "PAUSED"
    end
    draw.text(status, left, y + px(16), C.teal, { size = ctx.size(13) })
    local cx = right
    if inApp then
        -- (another app's song: which app, where the player's own tags were)
        cx = chipLeft(ctx, Format.clip(string.upper(appName(app.app)), 22), cx, y + px(13), C.teal)
    else
        if not gameSoundtrack then
            cx = chipLeft(ctx, "MY SONGS ONLY", cx, y + px(13), C.teal)
        end
        if playlistNamed(playingFrom) then
            cx = chipLeft(ctx, Format.clip(string.upper(playingFrom :: string), 22), cx, y + px(13), C.teal)
        end
    end

    -- The song.
    local title = if current then current.title else "No song playing"
    local artist = if current
        then (current.artist or (if current.mine then "Unknown artist" else "The game's soundtrack"))
        else "Pick a song below, or press play"
    if inApp then
        title = app.title
        artist = if app.artist ~= "" then app.artist elseif app.album ~= "" then app.album else appName(app.app)
    end
    draw.text(Format.clip(title, 44), left, y + px(38), C.white, { size = ctx.size(24) })
    draw.text(Format.clip(artist, 52), left, y + px(68), C.pale, { size = ctx.size(15) })
    if inApp then
        cx = chipLeft(ctx, if app.inGame then "MUSIC APP" else "OTHER APP", right, y + px(68), C.dim)
    elseif current then
        cx = chipLeft(ctx, if current.mine then "YOUR SONG" else "GAME SONG", right, y + px(68), C.dim)
    end

    -- Its time: the bar, the time gone under its left end and the length under its right.
    -- Picked (up / down, or pointed at), it brightens; Enter starts moving through the song with left / right.
    local barY = y + px(98)
    local barW = right - left
    local page = ctx.menu:current()
    local seekItem = page and page.items[SEEK_AT]
    local seekPicked = ctx.selected ~= nil and ctx.selected == seekItem
    local seeking = seekPicked and ctx.menu.editing == seekItem
    local green = pickedGreen(C)
    draw.rect(left, barY, barW, px(4), C.tealLine)
    local total = if current then current.seconds else nil
    local t = elapsed()
    if inApp then
        total = if (app.length or 0) > 0 then app.length else nil
        t = app.position or 0
    end
    if total and total > 0 then
        local done = barW * math.clamp(t / total, 0, 1)
        draw.rect(left, barY, done, px(4), if seeking then C.white elseif seekPicked then green else C.pale)
        if seekPicked then
            -- (picked: green; moving through the song, white)
            draw.rect(left + done - px(3), barY - px(5), px(6), px(14), if seeking then C.white else green)
        else
            draw.rect(left + done - px(1), barY - px(3), px(3), px(10), C.white)
        end
    end
    -- A click on the bar moves the song there; the wheel moves it a step; pointing at it picks it.
    if ctx.hit and total and total > 0 and (not inApp or app.canSeek) then
        local function pickSeek(m)
            local p = m:current()
            if p then
                p.focus = nil
                p.cursor = SEEK_AT
            end
        end
        -- (held down and dragged, it follows the pointer)
        ctx.hit(left - px(4), barY - px(8), barW + px(8), px(20), function(m, cx)
            pickSeek(m)
            seekTo(m, math.clamp((cx - left) / barW, 0, 1) * total)
        end, function(m, dir)
            seekTo(m, (if inApp then t else elapsed()) + dir * SEEK_STEP)
        end, pickSeek, true)
    end
    local timeColor = if seekPicked then C.white else C.dim
    draw.text(if seeking then "< " .. clock(t) .. " >" else clock(t), left, barY + px(9), timeColor, { size = ctx.size(12) })
    draw.text(if total then clock(total) else "--:--", right, barY + px(9), timeColor, { size = ctx.size(12), align = "right" })

    -- The buttons, centred.
    local focused = ctx.selected and ctx.selected.text == CONTROLS
    local at = ctx.menu.buttonAt[CONTROLS] or 2
    local playingNow = if inApp then app.playing == true else state == "playing"
    local kinds = { "prev", if playingNow then "pause" else "play", "next", "mode", "fav", "plist" }
    -- Round buttons (smooth images; the old drawn ones if the images can't be drawn): play / pause the biggest,
    -- previous / next smaller, then to their right the mode (its symbol: shuffle, repeat or in order), favorite and
    -- add to a playlist, smaller still. { width, height, icon size }
    local SIZES = {
        play = { 62, 62, 30 }, pause = { 62, 62, 30 },
        prev = { 46, 46, 20 }, next = { 46, 46, 20 },
        mode = { 34, 34, 17 }, fav = { 34, 34, 16 }, plist = { 34, 34, 16 },
    }
    local EXTRA = { mode = true, fav = true, plist = true }
    -- Previous / play / next centred in the card.
    local gap = px(18)
    local total = 0
    for i, kind in ipairs(kinds) do
        if not EXTRA[kind] then
            total += px(SIZES[kind][1]) + (if i > 1 then gap else 0)
        end
    end
    local bx = x + (w - total) / 2
    local buttonsLeft = bx
    -- Halfway between the time line (and its times) and the card's bottom.
    local midY = y + (px(98) + px(16) + ctx.h) / 2
    for i, kind in ipairs(kinds) do
        local size = SIZES[kind]
        local bw, bh = px(size[1]), px(size[2])
        local extraGap = px(8)
        if kind == "mode" then
            -- Order, favorite and add-to-playlist centred between NEXT and the window's right side.
            local nextRight = bx - gap
            local groupW = px(SIZES.mode[1]) + px(SIZES.fav[1]) + px(SIZES.plist[1]) + extraGap * 2
            bx = nextRight + ((x + w) - nextRight - groupW) / 2
        elseif EXTRA[kind] then
            bx -= gap - extraGap -- (closer together)
        end
        bx = math.floor(bx + 0.5) -- (buttons on whole pixels, so their icons sit evenly in them)
        local by = math.floor(midY - bh / 2 + 0.5)
        local on = focused and i == at
        local usable = (fullPlayer or kind ~= "pause") and not (inApp and EXTRA[kind])
        -- (picked: green, glowing, its icon dark)
        local fill = if on then pickedGreen(C) elseif usable then C.tealGlow else C.panel
        local color = if on then C.ink elseif usable then C.white else C.dim
        if on then
            glowRound(bx + bw / 2, by + bh / 2, bw, GLOW_GREEN)
        end
        if EXTRA[kind] then
            if not image(bx, by, bw, bh, "circle", fill) then
                draw.rect(bx, by, bw, bh, fill)
            end
            local is = px(size[3])
            local ix, iy = bx + (bw - is) / 2, by + (bh - is) / 2
            if kind == "mode" then
                -- The mode's own symbol: shuffle, repeat, or in order.
                if not image(ix, iy, is, is, mode, color) then
                    draw.text(string.sub(MODE_NAMES[mode], 1, 1), bx + bw / 2, by + (bh - ctx.size(14)) / 2, color,
                        { size = ctx.size(14), align = "center" })
                end
            elseif kind == "fav" then
                local fav = current ~= nil and isFavorite(current) and not inApp
                -- A favourite: a red heart (a deeper red on the picked button's pale fill).
                local red = if on then tocolor(0xC8, 0x10, 0x2E) else tocolor(0xE8, 0x2A, 0x3C)
                -- Centred in the button, on whole pixels (the picture's heart is centred in it).
                local hs = is + (is % 2) -- (an even size: the same margin all round in the even-sized button)
                local hx = math.floor(bx + (bw - hs) / 2 + 0.5)
                local hy = math.floor(by + (bh - hs) / 2 + 0.5)
                if not image(hx, hy, hs, hs, if fav then "heart" else "heart_line", if fav then red else color) then
                    draw.text(if fav then "<3" else "+", bx + bw / 2, by + (bh - ctx.size(14)) / 2, color,
                        { size = ctx.size(14), align = "center" })
                end
            else
                if not image(ix + px(1), iy, is, is, "plist_add", color) then
                    draw.text("+", bx + bw / 2, by + (bh - ctx.size(16)) / 2, color,
                        { size = ctx.size(16), align = "center" })
                end
                cardRects.plist = { x = bx, y = by, w = bw, h = bh }
            end
        else
            if not image(bx, by, bw, bh, "circle", fill) then
                draw.rect(bx, by, bw, bh, fill)
            end
            local is = px(size[3])
            if not image(bx + (bw - is) / 2, by + (bh - is) / 2, is, is, kind, color) then
                icon(kind, bx + bw / 2, by + bh / 2, is, color)
            end
        end
        -- (pressed: a ring pulses out from it once, as a chosen option's highlight does)
        local bp = ctx.menu.buttonPulse
        if bp and bp.text == CONTROLS and bp.index == i then
            local e = (os.clock() - bp.at) / BUTTON_PULSE
            if e < 1 then
                local d = bw * (1 + 0.45 * (1 - (1 - e) * (1 - e)))
                image(bx + bw / 2 - d / 2, by + bh / 2 - d / 2, d, d, "ring",
                    tocolor(0x80, 0xFF, 0xC8, math.floor(0xE0 * (1 - e) ^ 1.5 + 0.5)))
            end
        end
        if ctx.hit then
            local index = i
            ctx.hit(bx, by, bw, bh, function(m)
                local page = m:current()
                if page then
                    page.focus = nil
                    page.cursor = CONTROLS_AT
                end
                m.buttonAt[CONTROLS] = index
                m:activate()
            end, nil, function(m)
                -- Pointing at a button picks it.
                local page = m:current()
                if page then
                    page.focus = nil
                    page.cursor = CONTROLS_AT
                end
                m.buttonAt[CONTROLS] = index
            end)
        end
        bx += bw + gap
    end

    -- The volume: a slider between the card's left side and the buttons, centred on them. Its row (VOLUME_ROW) is in
    -- the card: up / down reach it, Enter starts changing it, left / right change it; the mouse clicks or wheels it.
    local item = ctx.menu:current() and ctx.menu:current().items[VOLUME_AT]
    local picked = ctx.selected ~= nil and ctx.selected == item
    local editing = picked and ctx.menu.editing == item
    local spaceL, spaceR = left + px(4), buttonsLeft - px(28)
    -- Three quarters of the room, in its middle.
    local inset = math.floor((spaceR - spaceL) * 0.125)
    local vl, vr = spaceL + inset, spaceR - inset
    if vr - vl > px(40) then
        local ts = ctx.size(11)
        local pct = string.format("%d%%", math.floor(volume * 100 + 0.5))
        -- The bar's middle on the buttons' middle; the label and the percentage above it.
        local barH, knobW, knobH = px(4), px(5), px(13)
        local barY = math.floor(midY - barH / 2)
        local labelY = barY - px(6) - ts
        local labelColor = if picked then C.white else C.dim
        draw.text(if editing then "< VOLUME >" else "VOLUME", vl, labelY, labelColor, { size = ts })
        draw.text(pct, vr, labelY, if picked then C.white else C.pale, { size = ts, align = "right" })
        local bw = vr - vl
        local t = math.clamp(volume, 0, 1)
        local green = pickedGreen(C)
        draw.rect(vl, barY, bw, barH, C.tealLine)
        draw.rect(vl, barY, bw * t, barH, if editing then C.white elseif picked then green else C.teal)
        -- (picked: green; being changed, white)
        draw.rect(vl + bw * t - knobW / 2, midY - knobH / 2, knobW, knobH,
            if editing then C.white elseif picked then green else C.pale)
        if not hasVolume then
            draw.text("needs music-volume.patch", vl, midY + knobH / 2 + px(4), C.dim, { size = ctx.size(10) })
        end
        if ctx.hit then
            local function pick(m)
                local page = m:current()
                if page then
                    page.focus = nil
                    page.cursor = VOLUME_AT
                end
            end
            ctx.hit(vl - px(8), labelY - px(4), bw + px(16), midY + knobH / 2 + px(4) - labelY + px(4), function(m, hx)
                pick(m)
                if not hasVolume then
                    m:warn("Volume needs music-volume.patch in the game build")
                    return
                end
                setVolume(math.clamp(math.floor(math.clamp((hx - vl) / bw, 0, 1) * 20 + 0.5) / 20, 0, 1))
            end, function(m, dir)
                if hasVolume then
                    setVolume(math.clamp(math.floor((volume + dir * 0.05) * 20 + 0.5) / 20, 0, 1))
                end
            end, pick, true)
        end
    end
end

-- The overlay ---------------------------------------------------------------------------------------------------------

-- The songs of `list` that match `query` (in the title or the artist, any case), under a header when `title` is given.
local function matches(song: Song, query: string): boolean
    if query == "" then
        return true
    end
    local q = string.lower(query)
    return string.find(string.lower(song.title), q, 1, true) ~= nil
        or (song.artist ~= nil and string.find(string.lower(song.artist), q, 1, true) ~= nil)
end

-- `pl`: the playlist whose tab the rows are in (a song picked there plays through that playlist); `skipFavs` leaves
-- out the favourites (shown above the rest).
-- Edit mode (the pencil over the songs list): in a playlist's tab, Enter picks a song up, up / down move it, Enter
-- puts it down (the order is saved at each step); its tab shows a red X that deletes the playlist.
local editMode = false
local grabbedKey: string? = nil

-- Moves `key` in `keys` one place up (-1) or down (1), past the keys `counts` says aren't shown beside it; false at
-- the top or the bottom already.
local function moveKey(keys: { string }, key: string, dir: number, counts: (string) -> boolean): boolean
    local i = table.find(keys, key)
    if not i then
        return false
    end
    local j = i + dir
    while keys[j] and not counts(keys[j]) do
        j += dir
    end
    if not keys[j] then
        return false
    end
    table.remove(keys, i)
    table.insert(keys, j, key)
    return true
end

-- After a move: the list rebuilt, the cursor still on the song.
local function followSong(m, song: Song)
    m:refresh()
    local page = m:current()
    local list = page and page.side
    if list then
        for r, it in ipairs(list.items) do
            if it.song and it.song.key == song.key then
                list.cursor = r
                list.free = false
                break
            end
        end
    end
end

-- Moves `song` one place up or down among `pl`'s songs shown.
local function moveInPlaylist(m, pl: Playlist, song: Song, dir: number)
    if moveKey(pl.keys, song.key, dir, function(k)
        return byKey[k] ~= nil and listed(byKey[k])
    end) then
        if (pl :: any).fav then
            saveFavorites()
        else
            savePlaylists()
        end
        followSong(m, song)
    end
end

-- Moves `song` one place up or down in the Songs tab, in its part of it: your songs or the game's (the sort becomes
-- Custom Order, starting from the order shown).
local function moveInSongs(m, song: Song, dir: number)
    if sortBy ~= "mine" then
        songOrder = {}
    end
    -- Every song in the order (in the order shown now: songs added since go after).
    local pos = {}
    for i, k in ipairs(songOrder) do
        pos[k] = i
    end
    for _, group in ipairs({ allMine, allTheirs }) do
        for _, sg in ipairs(group) do
            if not pos[sg.key] then
                table.insert(songOrder, sg.key)
                pos[sg.key] = #songOrder
            end
        end
    end
    local moved = moveKey(songOrder, song.key, dir, function(k)
        local other = byKey[k]
        return other ~= nil and listed(other) and other.mine == song.mine
    end)
    if sortBy ~= "mine" then
        sortBy = "mine"
        pcall(function()
            storage.set("sort", sortBy)
        end)
        m:say("Sort songs is now Custom Order")
    end
    orderPos = {}
    for i, k in ipairs(songOrder) do
        orderPos[k] = i
    end
    pcall(function()
        storage.set("song_order", table.concat(songOrder, "\n"))
    end)
    sortSongs()
    sift()
    followSong(m, song)
    if not moved then
        return
    end
end

local function songRows(items, title: string?, list: { Song }, query: string?, pl: Playlist?, skipFavs: boolean?)
    local shown = {}
    for _, song in ipairs(list) do
        if matches(song, query or "") and not (skipFavs and isFavorite(song)) then
            table.insert(shown, song)
        end
    end
    if title and #shown > 0 then
        table.insert(items, { kind = "header", text = title .. " (" .. #shown .. ")" })
    end
    for _, song in ipairs(shown) do
        table.insert(items, {
            kind = "action",
            song = song,
            text = song.title,
            value = function()
                if grabbedKey == song.key then
                    return "MOVING  UP / DOWN"
                end
                -- PLAYING / PAUSED only in the list it's playing from: its playlist's tab, or the Songs tab when it was
                -- picked there.
                local from = playlistNamed(playingFrom)
                local here = if pl then from == pl else from == nil
                if here and current and current.id == song.id and state ~= "stopped" then
                    return if state == "paused" then "PAUSED" else "PLAYING"
                end
                return song.artist
            end,
            icon = if isFavorite(song) then "heart" else nil,
            hot = function()
                return grabbedKey == song.key
            end,
            desc = if editMode
                then (if grabbedKey == song.key
                    then "Up / down move it, Enter puts it down (the order is saved)"
                    else "Edit mode: Enter picks it up to move it up or down the list")
                else (if fullPlayer then "Plays now" else "Plays now (during a ride)")
                    .. (if pl then ", then the rest of " .. pl.name else ""),
            run = function(mm)
                if editMode then
                    -- Picked up: up / down move it (in the playlist, or in the Songs tab), Enter (or Backspace, or a
                    -- click) puts it down where it is.
                    grabbedKey = song.key
                    mm:refresh()
                    mm:grab({
                        move = function(m2, dir)
                            if pl then
                                moveInPlaylist(m2, pl, song, dir)
                            else
                                moveInSongs(m2, song, dir)
                            end
                        end,
                        drop = function(m2)
                            grabbedKey = nil
                            m2:refresh()
                            m2:say(if pl then "Saved the order of " .. pl.name else "Saved the songs' order")
                        end,
                    })
                    return
                end
                local was = playingFrom
                playingFrom = if pl then pl.name else nil
                if not start(mm, song) then
                    playingFrom = was
                end
            end,
            on = {
                -- (DEL: your songs in the songs list; the game's are switched on and off with Game soundtrack)
                remove = if pl or not song.mine then nil else function(mm)
                    removeSong(mm, song)
                end,
                context = function(mm)
                    songOptions(mm, song, pl, mm:anchor())
                end,
            },
            onLabel = {
                remove = if pl or not song.mine then nil else function()
                    return "DELETE"
                end,
                context = "OPTIONS",
            },
        })
    end
end

local function toggle(text: string, desc: string, get: () -> boolean, set: (boolean) -> ())
    return { kind = "toggle", text = text, desc = desc, get = get, set = set }
end

-- A row for your songs only: faded, and saying why, while a music app has the player.
local function appDim(item)
    item.dim = function()
        return appMode
    end
    item.dimWhy = "Not used while a music app plays: pick one of your songs to switch back"
    return item
end

-- Each frame: what a music app plays now; one starting takes the player (Music Apps on); its song changing shows the
-- pop-up.
local function appStep()
    local before = (if app then app.title .. "\t" .. tostring(app.playing) .. tostring(app.inGame) else "-")
        .. tostring(appMode)
    if hasApps and appsOn then
        local ok, st = pcall((media :: any).getState)
        app = if ok and type(st) == "table" then st else nil
        if app and app.title == "" then
            app.title = appName(app.app) -- (an app that gives no title: its name)
        end
    else
        app = nil
    end
    local playing = appPlaying()
    if appsOn and playing and not appWasPlaying then
        enterApp()
    end
    if not app and appMode then
        appMode = false -- (the app's gone: the player is yours, silent until you pick a song)
    end
    appWasPlaying = playing
    if appMode and playing then
        local key = app.title .. "\t" .. (app.artist or "")
        if key ~= appSongKey then
            appSongKey = key
            local by = if app.artist ~= "" then app.artist else appName(app.app)
            nowPlaying = { song = { title = app.title, artist = by, mine = true } :: any, at = os.clock() }
        end
    end
    appSync()
    local after = (if app then app.title .. "\t" .. tostring(app.playing) .. tostring(app.inGame) else "-")
        .. tostring(appMode)
    if after ~= before and menu.isOpen then
        menu:refresh() -- (the Music Apps drawer's rows follow it)
    end
end

-- The Music Apps drawer (the second tab, under the songs'): the switch, what plays, its controls, how it works.
local function appsDrawer()
    local function info(text: string, value: () -> string, desc: string)
        return { kind = "action", text = text, value = value, desc = desc, run = function() end }
    end
    local function line(items, text: string)
        table.insert(items, { kind = "label", text = text })
    end
    return {
        title = "Music Apps",
        icon = "apps",
        tabDesc = "Spotify, Qobuz, YouTube in a browser: music apps, played through the game.",
        backLabel = "PLAYER",
        -- (the tab marked while a music app has the player)
        active = function()
            return appMode
        end,
        footer = function()
            if not hasApps then
                return "Needs the game update"
            elseif not appsOn then
                return "Off"
            end
            return if app then appName(app.app) .. (if app.playing then " is playing" else " is paused")
                else "Waiting for an app"
        end,
        build = function(m)
            local items = {}
            if not hasApps then
                table.insert(items, { kind = "header", text = "Music apps" })
                line(items, "This needs the Enhanced Menus game update")
                line(items, "(v2.1 or later) installed in the game.")
                return items
            end

            table.insert(items, toggle("Music Apps",
                "On: a browser or music app playing takes over the player, its sound through the game",
                function() return appsOn end,
                function(v)
                    appsOn = v
                    remember("apps_enabled", v)
                    if not v then
                        leaveApp(true)
                        app, appWasPlaying = nil, false
                        m:say("Music Apps off: the player is yours")
                    else
                        m:say("Music Apps on: play something in an app or a browser")
                    end
                    m:refresh()
                end))

            if not appsOn then
                table.insert(items, { kind = "header", text = "Off" })
                line(items, "Switch Music Apps on, then play a song in")
                line(items, "Spotify, Qobuz or YouTube in your browser:")
                line(items, "it takes over the player, through the game.")
            else
                table.insert(items, { kind = "header", text = "Now playing" })
                if not app then
                    line(items, "No app is playing anything right now.")
                    line(items, "Start a song in Spotify, Qobuz, or YouTube in")
                    line(items, "your browser, and it takes over the player.")
                else
                    table.insert(items, info("App", function()
                        return if app then appName(app.app) else "-"
                    end, "The app playing it"))
                    table.insert(items, info("Song", function()
                        return if app then app.title else "-"
                    end, "The song the app is on"))
                    if app.artist ~= "" then
                        table.insert(items, info("Artist", function()
                            return if app and app.artist ~= "" then app.artist else "-"
                        end, "Its artist, as the app gives it"))
                    end
                    if app.album ~= "" then
                        table.insert(items, info("Album", function()
                            return if app and app.album ~= "" then app.album else "-"
                        end, "Its album, as the app gives it"))
                    end
                    table.insert(items, info("Time", function()
                        if not app then
                            return "-"
                        end
                        local st = if app.playing then "Playing" else "Paused"
                        if (app.length or 0) > 0 then
                            return st .. "   " .. clock(app.position or 0) .. " / " .. clock(app.length)
                        end
                        return st
                    end, "Where the app is in the song (some apps don't say)"))
                    table.insert(items, info("Sound", function()
                        if not appMode then
                            return "The app's own"
                        end
                        return if app and app.inGame then "Through the game" else "The app's own"
                    end, "Through the game: the game's music volume and filters on it, the app itself turned down"))

                    table.insert(items, { kind = "header", text = "Controls" })
                    if appMode then
                        table.insert(items, {
                            kind = "action",
                            text = function()
                                return if appPlaying() then "Pause" else "Play"
                            end,
                            desc = "Pauses or plays the app (the player's play button does too)",
                            run = function()
                                appPress("toggle")
                            end,
                        })
                        table.insert(items, {
                            kind = "action",
                            text = "Next Song",
                            desc = "The app skips to its next song",
                            run = function()
                                appPress("next")
                            end,
                        })
                        table.insert(items, {
                            kind = "action",
                            text = "Previous Song",
                            desc = "The app goes back a song (or to this song's start, as the app likes)",
                            run = function()
                                appPress("previous")
                            end,
                        })
                        table.insert(items, {
                            kind = "action",
                            text = "Back to My Songs",
                            desc = "Pauses the app: the player is yours again (or pick one of your songs)",
                            run = function(mm)
                                leaveApp(true)
                                mm:say("Back to your songs")
                            end,
                        })
                    else
                        table.insert(items, {
                            kind = "action",
                            text = "Play Through the Game",
                            desc = "The app takes over the player (your song pauses)",
                            run = function(mm)
                                enterApp()
                                if not appPlaying() then
                                    appPress("play")
                                end
                                mm:say(appName(app and app.app) .. " has the player")
                            end,
                        })
                    end
                end
            end

            table.insert(items, { kind = "header", text = "How it works" })
            for _, text in ipairs({
                "Any app in Windows' media controls works:",
                "Spotify, Qobuz, YouTube or YouTube Music in a",
                "browser, Apple Music, TIDAL, VLC and more.",
                "Pick songs in the app; play, pause, skip and",
                "move through them from the player.",
                "Its sound plays through the game: the game's",
                "volume and filters apply; the app itself is",
                "turned down meanwhile, and put back after.",
                "One of your songs, or this switch off, takes",
                "the player back (the app pauses).",
            }) do
                line(items, text)
            end
            return items
        end,
    }
end

menu:register({
    id = "main",
    title = "Custom Music Player",
    card = { height = 206, draw = drawCard },
    start = CONTROLS_AT,
    -- Opening, the play / pause button is the one picked.
    buttonStart = { [CONTROLS] = 2 },
    build = function(m)
        local items = {}
        local function goTo(mm, row: number)
            local page = mm:current()
            if page then
                page.focus = nil
                page.cursor = row
            end
        end
        table.insert(items, {
            kind = "slider",
            inCard = true,
            text = "Song position",
            min = 0,
            max = 1,
            step = function()
                local total = songLength()
                return if total and total > 0 then math.min(SEEK_STEP / total, 1) else 0.05
            end,
            desc = "Enter, then left / right: back or forward " .. SEEK_STEP .. " seconds (your songs)",
            get = function()
                local total = songLength()
                local at = if appMode and app then app.position or 0 else elapsed()
                return if total and total > 0 then math.clamp(at / total, 0, 1) else 0
            end,
            set = function(v)
                local total = songLength()
                if total and total > 0 then
                    seekTo(m, v * total)
                end
            end,
        })
        table.insert(items, {
            kind = "buttons",
            inCard = true,
            text = CONTROLS,
            onLeft = function(mm)
                goTo(mm, VOLUME_AT)
            end,
            desc = function()
                local at = m.buttonAt[CONTROLS] or 2
                if appMode and at >= 4 then
                    return "For your songs only: not used while a music app plays"
                elseif appMode then
                    return "Left / right pick a button, Enter presses it: they work " .. appName(app and app.app)
                end
                if at == 4 then
                    return "The order: " .. MODE_NAMES[mode] .. " (Enter changes it: shuffle, repeat, in order)"
                elseif at == 5 then
                    return if current and isFavorite(current)
                        then "Takes the song out of your favorites"
                        else "Favorites the song: it goes in your Favorites playlist, with a heart"
                elseif at == 6 then
                    return "Adds the song to one of your playlists, or to a new one"
                end
                return "Left / right pick a button, Enter presses it"
            end,
            buttons = {
                { label = "PREVIOUS", run = previous },
                { label = "PLAY / PAUSE", run = playPause },
                { label = "NEXT", run = skip },
                { label = "MODE", run = function(mm)
                    if appMode then
                        mm:warn("The order is for your songs: not used while a music app plays")
                        return
                    end
                    local i = table.find(MODES, mode) or 1
                    mode = MODES[(i % #MODES) + 1]
                    pcall(function()
                        storage.set("play_mode", mode)
                    end)
                    mm:say(if mode == "shuffle" then "Shuffle: songs in a random order"
                        elseif mode == "repeat" then "Repeat: the song starts again when it ends"
                        else "In order: songs in the list's order")
                end },
                { label = "FAVORITE", run = function(mm)
                    if appMode then
                        mm:warn("Favorites are for your songs: not used while a music app plays")
                    elseif current then
                        toggleFavorite(mm, current)
                    else
                        mm:warn("No song playing")
                    end
                end },
                { label = "ADD TO PLAYLIST", run = function(mm)
                    if appMode then
                        mm:warn("Playlists are for your songs: not used while a music app plays")
                    elseif current then
                        addToPlaylistMenu(mm, current, cardRects.plist)
                    else
                        mm:warn("No song playing")
                    end
                end },
            },
        })
        table.insert(items, {
            kind = "slider",
            inCard = true,
            text = "Volume",
            jump = { [-1] = SEEK_AT },
            onRight = function(mm)
                goTo(mm, CONTROLS_AT)
                mm.buttonAt[CONTROLS] = 1
            end,
            min = 0,
            max = 1,
            step = 0.05,
            desc = if hasVolume
                then "The music's volume (the game's songs and yours)"
                else "Needs music-volume.patch in the game build",
            get = function()
                return volume
            end,
            set = function(v)
                if not hasVolume then
                    m:warn("Volume needs music-volume.patch in the game build")
                    return
                end
                setVolume(v)
            end,
            format = function(v)
                return string.format("%d%%", math.floor(v * 100 + 0.5))
            end,
        })
        -- The settings, always shown under the player in its window.
        table.insert(items, { kind = "header", text = "Settings" })
        table.insert(items, {
            kind = "action",
            text = "Sort Songs",
            value = function()
                return SORT_NAMES[sortBy]
            end,
            desc = "A - Z, by artist, or Custom Order (the order you move songs into with edit mode)",
            run = function(mm)
                local i = table.find(SORTS, sortBy) or 1
                sortBy = SORTS[(i % #SORTS) + 1]
                pcall(function()
                    storage.set("sort", sortBy)
                end)
                sortSongs()
                sift()
                mm:refresh()
                mm:say(if sortBy == "artist" then "Songs sorted by artist"
                    elseif sortBy == "mine" then "Custom Order: move songs with the pencil's edit mode"
                    else "Songs sorted A - Z")
            end,
        })
        table.insert(items, appDim(toggle("Continuous",
            "The song playing keeps playing through the menus and runs (switches Event playlists off)",
            function() return continuous end,
            function(v)
                continuous = v
                remember("continuous", v)
                if v and eventMusic then
                    eventMusic = false
                    remember("event_playlists", false)
                    m:say("Continuous on: Event playlists switched off")
                end
                m:refresh()
            end)))
        table.insert(items, toggle("Pop-Ups In Runs", "The \"now playing\" card when a song starts while you ride",
            function() return popupsInRun end, function(v) popupsInRun = v; remember("popups_in_run", v) end))
        table.insert(items, appDim(toggle("Event Playlists",
            "RACE IT! / TRICK IT! / SURVIVE IT! playlists play in their runs; the menus pick up where they left off",
            function() return eventMusic end,
            function(v)
                eventMusic = v
                remember("event_playlists", v)
                if v and continuous then
                    continuous = false
                    remember("continuous", false)
                    m:say("Event playlists on: Continuous switched off")
                end
                if v and next(eventDeleted) then
                    -- (switched on again: deleted event playlists come back, empty)
                    eventDeleted = {}
                    saveEventDeleted()
                end
                m:refresh()
            end)))
        table.insert(items, appDim(toggle("Game Soundtrack", "On: the game's songs too. Off: only yours (the player takes over).",
            function() return gameSoundtrack end,
            function(v)
                gameSoundtrack = v
                remember("game_soundtrack", v)
                m:refresh()
                if not v and (current == nil or not current.mine) and (riding() or fullPlayer) then
                    start(m, nextSong(mine))
                end
            end)))
        table.insert(items, appDim(toggle("Menu Music", if fullPlayer
                then "On: the game's own music in the menus. Off: your songs play there instead."
                else "Needs music-player.patch in the game build",
            function() return gameMenuMusic end,
            function(v)
                gameMenuMusic = v
                applyMenuMusic()
                pcall(function()
                    storage.set("game_menu_music", v)
                end)
                if not fullPlayer or riding() then
                    return
                end
                if v then
                    -- Back to the game's menu music.
                    takeOverAt = nil
                    if state ~= "stopped" then
                        stop(nil)
                    end
                    m:say("The game's menu music")
                elseif state ~= "playing" and #mine > 0 then
                    if startAny(mine) then
                        m:say("Your songs in the menus")
                    else
                        m:warn("Couldn't start your songs: run Update Custom Music, then restart the game")
                    end
                end
            end)))
        table.insert(items, {
            kind = "action",
            text = "Open Songs Folder",
            desc = if openFolder ~= nil
                then (songsFolder or "Shows your songs folder in Explorer")
                else "Needs open-folder.patch in the game build",
            run = function(mm)
                if openFolder == nil then
                    mm:warn("Opening the folder needs open-folder.patch in the game build")
                    return
                end
                local ok, err = pcall(openFolder, songsFolder)
                if not ok then
                    mm:warn(tostring(err))
                elseif err then
                    mm:say("Opened your songs folder (the game keeps running behind it)")
                end
            end,
        })
        if #gone > 0 then
            table.insert(items, {
                kind = "page",
                page = "removed",
                text = function()
                    return "Removed Songs (" .. #gone .. ")"
                end,
                desc = "Songs you removed with DEL; pick one to put it back",
            })
        end
        -- Down from the buttons skips the volume beside them, to the settings.
        for i = VOLUME_AT + 1, #items do
            local it = items[i]
            if not it.inCard and it.kind ~= "header" and it.kind ~= "label" then
                items[CONTROLS_AT].jump = { [-1] = SEEK_AT, [1] = i }
                items[VOLUME_AT].jump = { [-1] = SEEK_AT, [1] = i }
                -- (and up from the bar, back to the player's buttons, not the ones at its top)
                it.jump = { [-1] = CONTROLS_AT }
                break
            end
        end
        return items
    end,
    -- The songs, in a drawer to the player's left, and under its tab the music apps' (Music Apps): left goes onto the
    -- tabs, Enter (or a click) pulls the lit one's drawer out, the right arrow goes back to the player, back tucks it
    -- away.
    drawers = { {
        title = "Songs",
        icon = "list",
        -- (the tab marked while your songs are what the player plays)
        active = function()
            return not appMode and current ~= nil and state ~= "stopped"
        end,
        -- Bottom right of the list: the selected song's number of all of them.
        footer = function(list)
            local total, at = 0, nil
            for i, item in ipairs(list.items) do
                if item.song then
                    total += 1
                    if i == list.cursor then
                        at = total
                    end
                end
            end
            return if at then at .. " / " .. total else tostring(total) .. " songs"
        end,
        -- A search box over the list (typing filters it by title or artist); it needs the game build to pass on the
        -- letters (typing-keys.patch).
        search = if canType then "Search songs" else "Search needs typing-keys.patch",
        -- Its tabs: all the songs, each playlist, and the playlists
        -- folder ("+ New": make, open, rename and delete them).
        tabs = function()
            local names = { "Songs" }
            if favShown() then
                table.insert(names, favList.name)
            end
            for _, pl in ipairs(playlists) do
                table.insert(names, pl.name)
            end
            table.insert(names, "+ New")
            for _, pl in ipairs(shownEvents()) do
                table.insert(names, pl.name)
            end
            return names
        end,
        -- The event playlists' tabs against the strip's right end.
        rightTabs = function()
            return #shownEvents()
        end,
        -- In edit mode each of your playlists' tabs keeps room for its X (the event ones can't be deleted).
        xTab = function(m, i: number)
            local f = firstTabs()
            return editMode and i > f and i <= #playlists + f
        end,
        -- Over the list, right of the tabs: the pencil (edit mode on / off); in edit mode, on a playlist's tab, a red X
        -- in its tab deletes it.
        controls = function(m, tab: number)
            local cs = {}
            local t = tabOf(tab)
            local pl = if type(t) == "table" and not t.event and not t.fav then t else nil
            if editMode and pl then
                table.insert(cs, {
                    icon = "x",
                    place = "tab",
                    desc = "Deletes the playlist " .. pl.name .. " (its songs stay)",
                    run = function(mm)
                        deletePlaylist(mm, pl)
                    end,
                })
            end
            table.insert(cs, {
                icon = "pencil",
                place = "right",
                on = editMode,
                desc = if editMode
                    then "Edit mode is on: Enter picks a song up to move it; in a playlist's tab its X deletes it"
                    else "Edit mode: move songs up and down the lists, delete playlists",
                run = function(mm)
                    editMode = not editMode
                    if mm.grabbing then
                        mm:drop()
                    end
                    grabbedKey = nil
                    mm:refresh()
                    local page = mm:current()
                    local list = page and page.side
                    if list and list.controls and list.cursor == -1 then
                        list.topAt = #list.controls -- (still on the pencil)
                    end
                    mm:say(if editMode then "Edit mode on: open a playlist's tab to move its songs or delete it"
                        else "Edit mode off")
                end,
            })
            return cs
        end,
        build = function(m, query: string, tab: number?)
            local items = {}
            tab = tab or 1
            local t = tabOf(tab)
            local pl = if type(t) == "table" then t else nil
            if pl then
                -- A playlist: its songs in the order they were added.
                local songs = playlistSongs(pl)
                if #songs == 0 and pl.event then
                    table.insert(items, { kind = "label", text = "No songs in " .. pl.name })
                elseif #songs == 0 then
                    table.insert(items, { kind = "label", text = "No songs in " .. pl.name .. " yet: in Songs, press" })
                    table.insert(items, { kind = "label", text = m:keyName("context") .. " (or right click) on a song." })
                else
                    songRows(items, nil, songs, query, pl)
                end
            elseif t == "folder" then
                -- The playlists folder.
                table.insert(items, {
                    kind = "action",
                    text = "+ New playlist",
                    desc = "Name a new playlist; it gets a tab here",
                    run = function(mm)
                        newPlaylist(mm, nil)
                    end,
                })
                table.insert(items, { kind = "header", text = "Playlists (" .. #playlists .. ")" })
                if #playlists == 0 then
                    table.insert(items, { kind = "label", text = "No playlists yet." })
                end
                for i, p in ipairs(playlists) do
                    if matches({ title = p.name } :: any, query) then
                        local n = #playlistSongs(p)
                        table.insert(items, {
                            kind = "action",
                            text = p.name,
                            value = n .. (if n == 1 then " song" else " songs"),
                            desc = "Opens it. " .. m:keyName("context") .. ": rename or delete it",
                            run = function(mm)
                                mm:setTab(playlistTab(i))
                            end,
                            on = { context = function(mm)
                                playlistOptions(mm, p, i)
                            end },
                            onLabel = { context = "OPTIONS" },
                        })
                    end
                end
                return items
            else
                -- All the songs: yours, then the game's (the favourites with a heart; they're in the Favorites tab too).
                if #mine == 0 then
                    table.insert(items, { kind = "label", text = "Put songs in your Custom Music folder," })
                    table.insert(items, { kind = "label", text = if following()
                        then "they show up here by themselves."
                        else "run Update Custom Music, restart the game." })
                else
                    songRows(items, nil, mine, query)
                end
                if gameSoundtrack and #theirs > 0 then
                    songRows(items, "The game's songs", theirs, query)
                end
            end
            if query ~= "" and #items == 0 then
                table.insert(items, { kind = "label", text = "No songs match \"" .. query .. "\"" })
            end
            return items
        end,
    }, appsDrawer() },
})

-- Deletes a removed song for good: out of the Removed songs page, its favourite and every playlist; your song's file
-- is deleted from the songs folder (the game's songs only leave the player).
local function deleteForever(m, song: Song)
    m:confirm("Delete this song for good?", label(song), "DELETE", function(mm)
        wipeSong(song)
        sift()
        mm:refresh()
        mm:say(if not song.mine then "Deleted " .. label(song) .. " from the player"
            elseif following() then "Deleted " .. label(song) .. " from the songs folder"
            else "Deleted " .. label(song) .. ": run Update Custom Music to send its file to the Recycle Bin")
    end)
end

-- A removed song's options: put it back, or delete it for good.
local function removedOptions(m, song: Song)
    m:dropdown({
        {
            text = "Restore",
            desc = if song.mine
                then (if following() then "Puts it back in the player and the game"
                    else "Puts it back in the player (run Update Custom Music if you ran it since removing it)")
                else "Puts it back in the player",
            run = function(mm)
                restoreSong(mm, song)
            end,
        },
        {
            text = "Delete for good",
            desc = if song.mine
                then (if following() then "Off the player for good; its file goes to the Recycle Bin"
                    else "Off the player for good; Update Custom Music sends its file to the Recycle Bin")
                else "Off the player for good (the game's own songs stay in the game)",
            run = function(mm)
                deleteForever(mm, song)
            end,
        },
    }, nil, label(song))
end

menu:register({
    id = "removed",
    title = "Removed Songs",
    subtitle = "Pick a song to restore it or delete it for good",
    build = function(m)
        local items = {}
        if #gone == 0 then
            table.insert(items, { kind = "label", text = "No removed songs." })
        end
        for _, song in ipairs(gone) do
            table.insert(items, {
                kind = "action",
                text = song.title,
                value = function()
                    if song.out and not removed[song.key] then
                        return "PUT BACK: RUN UPDATE"
                    end
                    return if song.mine then song.artist else "The game's"
                end,
                desc = "Enter (or " .. m:keyName("context") .. ", or a right click): restore it, or delete it for good",
                run = function(mm)
                    removedOptions(mm, song)
                end,
                on = { context = function(mm)
                    removedOptions(mm, song)
                end },
                onLabel = { context = "OPTIONS" },
            })
        end
        table.insert(items, { kind = "action", text = "Back", run = function(mm) mm:back() end })
        return items
    end,
})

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
        and not Compat.isResults()
end

addEventHandler("onClientKey", root, function(key, down)
    if down and padOpenBlocked(key) then
        return
    end
    menu:key(key, down)
end)

local wasRiding: boolean? = nil
-- As a ride starts or ends: how soon the player takes the music over (seconds), and how long its song fades in.
local TAKE_OVER_RIDE, TAKE_OVER_MENUS, SWITCH_FADE = 0.6, 0.15, 0.8
-- The menus' song when a run started ({ song, at, from }), and whether an event playlist played in that run; after it,
-- the song to carry on with once the player takes over the menus' music again.
local menuSpot: { song: Song, at: number, from: string? }? = nil
local resumeSpot: { song: Song, at: number, from: string? }? = nil
local eventPlayed = false
-- Continuous: the song playing as a run started or ended ({ song, at, from, t (os.clock() then), paused }), picked up
-- once the player takes over the music again.
local carrySpot: { song: Song, at: number, from: string?, t: number, paused: boolean }? = nil

-- The event playlist for the run being ridden (by getInstance's mode: race..., trick..., survive...), when it has
-- songs the player has.
local function eventPlaylist(): Playlist?
    if getInstance == nil then
        return nil
    end
    local ok, inst = pcall(getInstance)
    if not ok or type(inst) ~= "table" or type(inst.mode) ~= "string" then
        return nil
    end
    for _, pl in ipairs(shownEvents()) do
        if string.sub(inst.mode, 1, #(pl.event :: string)) == pl.event and #playlistSongs(pl) > 0 then
            return pl
        end
    end
    return nil
end

-- Your songs folder, followed by the game ---------------------------------------------------------------------------

-- A song as the new list has it (the same key), or nil when it's gone from it.
local function again(song: Song?): Song?
    if not song then
        return nil
    end
    local s = byKey[song.key]
    if s and s.mine and s.out then
        return nil
    end
    return s
end

-- The song list the game handed over after your songs folder changed: the lists, sorts, favourites and playlists
-- (kept by key) now from it; the playing song carries on (the game keeps it playing) unless it's gone.
local seenSerial = 0
local nextLook = 0
local function takeIn(lines: { string }, message: string)
    readLibrary(libraryOf(lines))
    findOrder()
    sortSongs()
    takeFresh()
    keySongs()
    sift()
    local playing = current and state ~= "stopped"
    local now = again(current)
    if current and not now then
        current = nil
        if playing then
            state = "stopped"
            local q = queue()
            if #q > 0 and (riding() or fullPlayer) then
                startAny(q)
            end
        end
    elseif now then
        current = now
    end
    local kept = {}
    for _, h in ipairs(history) do
        local s = again(h)
        if s then
            table.insert(kept, s)
        end
    end
    history = kept
    if nowPlaying then
        local s = again(nowPlaying.song)
        if s then
            nowPlaying.song = s
        else
            nowPlaying = nil
        end
    end
    if menuSpot then
        menuSpot.song = again(menuSpot.song) or menuSpot.song
    end
    if resumeSpot then
        resumeSpot.song = again(resumeSpot.song) or resumeSpot.song
    end
    if carrySpot then
        carrySpot.song = again(carrySpot.song) or carrySpot.song
    end
    if menu.isOpen then
        menu:refresh()
        menu:say("Your songs folder: " .. message)
    end
    print("custom-music: your songs folder changed (" .. message .. "): " .. #mine .. " songs of yours")
end

-- Asked twice a second: a new song list from the game.
local function lookForSongs(now: number)
    if getCustomMusic == nil or getCustomMusicSongs == nil or now < nextLook then
        return
    end
    nextLook = now + 0.5
    local ok, cm = pcall(getCustomMusic)
    if not ok or cm == nil or cm.serial == seenSerial then
        return
    end
    seenSerial = cm.serial
    local got, lines = pcall(getCustomMusicSongs)
    if got and type(lines) == "table" and #lines > 0 then
        takeIn(lines, if cm.message ~= "" then cm.message else "songs updated")
    end
end

local function reset()
    if state == "paused" and fullPlayer then
        musicPlayer(if appMode then "stop" else "resume")
    end
    state, current, history = "stopped", nil, {}
end

-- The "now playing" pop-up: a card in the bottom left corner of the screen for a few seconds when a song of the
-- player's starts, sliding in from the left and back out, in the menus and (with "Pop-ups in runs" on) in a ride; not while
-- the player itself is open.
local POPUP_SECONDS, POPUP_IN, POPUP_OUT = 10, 0.45, 0.45
-- How much of the card shows past the screen's edge (stage units at 720 high, before the 0.7 scale); a long title's
-- scroll: held this long at its start, then this many units a second (smoothly, clipped to the card; on a game without
-- clipped text, this many characters a second), a gap between its end and its start again.
local POPUP_SHOWN = 250
local POPUP_HOLD, POPUP_SPEED, POPUP_SCROLL, POPUP_GAP = 1.2, 55, 6, "     "
-- Clipped text (the Enhanced Menus game update's clipX and clipW): nil until tried.
local clipText: boolean? = nil

-- Another mod's menu open (the cheat menu, ...): the card is drawn as under that menu's backdrop (black at 0x66),
-- easing in and out with it, so the menu stays in front (each mod draws over the ones before it, so it can't simply
-- be drawn under it).
local BACKDROP_SHADE, SHADE_EASE = 1 - 0x66 / 255, 0.22
local popupShade, shadeAt = 1, nil

local function rgba(r: number, g: number, b: number, a: number): number
    local function c(v: number): number
        return math.clamp(math.floor(v + 0.5), 0, 255)
    end
    local k = popupShade
    return tocolor(c(r * k), c(g * k), c(b * k), c(a))
end

local function shadeStep(now: number)
    local other = menu.overlay ~= nil and menu.overlay ~= getResourceName()
    local target = if other then BACKDROP_SHADE else 1
    local dt = if shadeAt then math.clamp(now - shadeAt, 0, 0.1) else 1
    shadeAt = now
    local step = (1 - BACKDROP_SHADE) * dt / SHADE_EASE
    popupShade = if popupShade < target then math.min(popupShade + step, target) else math.max(popupShade - step, target)
end

local function drawPopup(now: number)
    local np = nowPlaying
    if not np then
        return
    end
    local t = now - np.at
    if t > POPUP_SECONDS then
        nowPlaying = nil
        return
    end
    if menu.isOpen then
        return
    end
    shadeStep(now)
    if not popupsInRun and riding() then
        return
    end
    local view = { left = 0, top = 0, right = 1280, bottom = 720 }
    if getScreen then
        local ok, sc = pcall(getScreen)
        if ok and sc and sc.right > sc.left and sc.bottom > sc.top then
            view = sc
        end
    end
    local k = math.clamp((view.bottom - view.top) / 720, 0.5, 4) * 0.7
    local function u(v: number): number
        return v * k
    end
    -- A card that slides in from past the screen's edge, stays, then slides back out the same way (eased both ways),
    -- fading only at the very ends. It stays tucked against the right edge, partly past it (a tab sticking out of the
    -- side), its words in the part on screen: in the menus in the top right corner; in a run, halfway down the screen.
    local tuck = u(70) -- (how much of the card stays past the screen's edge)
    local w, h = u(POPUP_SHOWN) + tuck, u(79)
    local pad = u(15)
    local margin = u(24)
    local inT = math.clamp(t / POPUP_IN, 0, 1)
    local outT = math.clamp((t - (POPUP_SECONDS - POPUP_OUT)) / POPUP_OUT, 0, 1)
    local slideIn = 1 - (1 - inT) ^ 3
    local slideOut = outT ^ 3
    local away = (1 - slideIn) + slideOut
    local x, y
    local x0 = view.right + tuck - w
    x = x0 + away * (view.right - x0 + margin)
    if riding() then
        y = view.top + (view.bottom - view.top - h) / 2
    else
        y = view.top + margin
    end
    local fade = math.clamp(inT * 3, 0, 1) * math.clamp((1 - outT) * 3, 0, 1)
    local a = 255 * fade
    -- The card, an accent down its left, a round note badge, then the words.
    if not image(x, y, w, h, "panel", rgba(6, 23, 34, 225 * fade)) then
        draw.rect(x, y, w, h, rgba(6, 23, 34, 225 * fade))
    end
    draw.rect(x + u(8), y + pad, u(3), h - pad * 2, rgba(110, 183, 198, a))
    local bs = u(44)
    local bx, by = x + u(18), y + (h - bs) / 2
    if image(bx, by, bs, bs, "circle", rgba(110, 183, 198, a)) then
        image(bx + bs * 0.22, by + bs * 0.22, bs * 0.56, bs * 0.56, "note", rgba(6, 23, 34, a))
    end
    local tx = bx + bs + u(13)
    local song = np.song
    local small, big, mid = u(12), u(21), u(15)
    -- The three lines, centred down the card.
    local block = small + u(3) + big + u(4) + mid
    local ty = y + (h - block) / 2
    draw.text("NOW PLAYING", tx, ty, rgba(110, 183, 198, a), { size = math.clamp(small, 6, 128) })
    local avail = x + w - tuck - u(10) - tx
    -- A line too long for the card scrolls through it (held at its start first), so the card stays narrow.
    local function fit(text: string, size: number): string
        local room = math.max(math.floor(avail / (size * 0.5)), 6)
        if #text <= room then
            return text
        end
        local loop = text .. POPUP_GAP
        local shift = math.floor(math.max(t - POPUP_HOLD, 0) * POPUP_SCROLL) % #loop
        return (loop .. loop):sub(shift + 1, shift + room)
    end
    -- Smoothly: the line slid left through a window the card's width, a second copy following it round. (Its width is
    -- only estimated, generously, so the copies never overlap; a short line isn't moved at all.)
    local function line(text: string, ly: number, size: number, colour: number)
        local opts = { size = math.clamp(size, 6, 128) }
        local wide = #text * size * 0.56
        if wide <= avail or clipText == false then
            if wide > avail then
                text = fit(text, size)
            end
            draw.text(text, tx, ly, colour, opts)
            return
        end
        local span = wide + size * 2
        local shift = (math.max(t - POPUP_HOLD, 0) * u(POPUP_SPEED)) % span
        local clipped = { size = opts.size, clipX = tx, clipW = avail }
        local ok = pcall(draw.text, text, tx - shift, ly, colour, clipped)
        if not ok then
            clipText = false
            draw.text(fit(text, size), tx, ly, colour, opts)
            return
        end
        clipText = true
        draw.text(text, tx - shift + span, ly, colour, clipped)
    end
    line(song.title, ty + small + u(3), big, rgba(255, 255, 255, a))
    local artist = song.artist or (if song.mine then "" else "The game's soundtrack")
    if artist ~= "" then
        line(artist, ty + small + u(3) + big + u(4), mid, rgba(195, 253, 249, a))
    end
end

-- (v3.1) A song of this mod's ended: the game says so.
local songEnded = false
addEventHandler("onClientSongEnd", root, function(id: string)
    if current and current.id == id then
        songEnded = true
    end
end)

addEventHandler("onClientRender", root, function()
    local now = os.clock()
    -- (the game's pause menu holds the music: the song's time stands still with it, so its end isn't taken early)
    gameHold(riding() and paused())
    lookForSongs(now)
    saveRecent(now)
    local r = riding()
    if r ~= wasRiding then
        -- A ride starts or ends: the game's music takes over; give it a moment, then take over again when wanted.
        -- (Continuous: the song playing now carries on through it, from where it was.)
        carrySpot = if continuous and wasRiding ~= nil and current and state ~= "stopped"
            then { song = current, at = elapsed(), from = playingFrom, t = now, paused = state == "paused" }
            else nil
        if r and wasRiding == false then
            -- Into a run: where the menus' song was (it carries on there after the run, if an event playlist played).
            menuSpot = if current and state ~= "stopped"
                then { song = current, at = elapsed(), from = playingFrom }
                else nil
            eventPlayed = false
        end
        if not r and eventPlayed then
            -- Out of a run an event playlist played in: back to what played before it.
            playingFrom = if menuSpot then menuSpot.from else nil
            resumeSpot = menuSpot
            eventPlayed = false
        end
        reset()
        -- In the menus: your songs while Menu music (the game's) is off.
        local want = if r then (not gameSoundtrack or chainSongs or eventMusic) else (not gameMenuMusic and fullPlayer)
        -- (soon after: into a ride before the level picks a song of its own, back in the menus before the ride's song
        -- has faded away)
        local delay = if wasRiding == nil then 3 elseif r then TAKE_OVER_RIDE else TAKE_OVER_MENUS
        takeOverAt = if want and (#mine > 0 or (r and eventMusic)) then now + delay else nil
        if carrySpot and (r or fullPlayer) then
            takeOverAt = now + delay
        end
        if not r and not takeOverAt then
            resumeSpot = nil -- (the game's own menu music plays)
        end
        wasRiding = r
    end
    if takeOverAt and now >= takeOverAt then
        takeOverAt = nil
        local ev = if r and eventMusic then eventPlaylist() else nil
        local carry = carrySpot
        carrySpot = nil
        local carryAt = if carry then carry.at + (if carry.paused then 0 else now - carry.t) else 0
        if carry and listed(carry.song) and start(nil, carry.song, false, carryAt, SWITCH_FADE) then
            -- Continuous: the same song, from where it had got to (the time since counted: your songs; the game's
            -- start again), in the list or playlist it was playing from.
            playingFrom = carry.from
            nowPlaying = nil
            if carry.paused and fullPlayer then
                pause(nil)
            end
        elseif ev then
            -- A run of an event with its playlist: that plays (NEXT and PREVIOUS in it).
            playingFrom = ev.name
            eventPlayed = true
            startAny(queue(), nil, SWITCH_FADE)
        elseif not r and resumeSpot then
            -- Back in the menus after a run: the song from before it, from where it was (your songs; the game's
            -- start again).
            local spot = resumeSpot
            resumeSpot = nil
            local at = if spot.at > 2 then spot.at else nil
            if not (listed(spot.song) and start(nil, spot.song, false, at, SWITCH_FADE)) then
                startAny(if playlistNamed(playingFrom) then queue() else mine, nil, SWITCH_FADE)
            end
        elseif #mine > 0 or playlistNamed(playingFrom) then
            startAny(if playlistNamed(playingFrom) then queue() else mine, nil, SWITCH_FADE)
        end
    end
    -- A song of yours ended: the next one starts (Continuous, your songs only, or the menus' music).
    -- Repeat starts the same song again. (In the menus, a song that ends leaves silence otherwise: the game's menu
    -- music was stopped for it.)
    local chaining = mode == "repeat" or chainSongs or continuous or (r and not gameSoundtrack) or (not r and not gameMenuMusic and fullPlayer)
    local ended = songEnded
    songEnded = false
    if state == "playing" and current and chaining and ended then
        local q = queue() -- (the playlist the song was picked from, or all the songs)
        local again = if mode == "repeat" then current else nextSong(q)
        local ok = if mode == "repeat" then start(nil, again, false) else startAny(q, again)
        if not ok then
            state = "stopped"
        end
    end
    appStep()
    menu:render()
    menu:drawShortcut(1, "MUSIC PLAYER")
    drawPopup(now)
end)

-- (v3.1) The controls of the mod's Controls page (play / pause, next, previous), in the menus and in runs.
addEventHandler("onClientAction", root, function(action: string, down: boolean)
    if not down then
        return
    end
    if action == "play_pause" then
        playPause(nil)
    elseif action == "next" then
        skip(nil)
    elseif action == "previous" then
        previous(nil)
    end
end)

addEventHandler("onClientResourceStop", resourceRoot, function()
    if captureMenuKeys then
        captureMenuKeys(false)
    end
    if fullPlayer and state == "paused" then
        musicPlayer("resume")
    end
end)

print(
    "custom-music: "
        .. #mine
        .. " songs of yours, "
        .. #theirs
        .. " of the game's; press "
        .. table.concat(keys.toggle or {}, " or ")
        .. " for the player"
        .. (if fullPlayer then "" else " (this game build has no music-player.patch: no pause, stop or menu music)")
        .. (if keyPatch then "" else " (numpad: 8/2 move, 4/6 buttons, 5 presses, 0 back)")
)
return true
