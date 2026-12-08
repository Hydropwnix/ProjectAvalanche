--!strict
--[[
    Custom Music Player v3.1.0 (Project Avalanche v0.4.3, Script API level 2) by Hydropwnix: the player as a page of the
    game's own menus, when the game has no Enhanced Menus v2 game update (else lib/player.luau runs).

    The player is a native page of the game: Options > Mods > Custom Music Player, or the pause menu's Mods in a run.
    Give it a key there (Y on the Mods list): F2 or R3 opens it the way the old versions did.

    The songs are the player's own audio files ([permissions] files = ["audio"]): the game keeps them in this mod's
    songs folder (Open the songs folder, or Add songs... to pick some), plays MP3, M4A (AAC-LC), OGG, FLAC and WAV, and
    lists them with files.list. The folder is read again every few seconds, so songs added, removed or renamed there
    show up by themselves. No Python, ffmpeg or game update.

    Favourites, playlists, the volume, shuffle and repeat are kept in the package's storage, by song id.
]]

type Row = { [string]: any }
type Song = { id: string, name: string }
type Playlist = { name: string, songs: { string }, event: string? }

local RESCAN_EVERY = 3.0 -- seconds between looks at the songs folder
local CARD_FOR = 4.0 -- seconds the Now Playing card stays up
local NAME_MAX = 60
local EVENT_LISTS = {
    { name = "RACE IT!", event = "race" },
    { name = "TRICK IT!", event = "trick" },
    { name = "SURVIVE IT!", event = "survive" },
}
local REPEATS = { "Off", "All", "One" }

-- Settings (resource.toml [settings]; the Mods page changes them while the game runs).
local settings: { [string]: any } = {
    in_menus = get("in_menus") ~= false,
    in_rides = get("in_rides") ~= false,
    event_playlists = get("event_playlists") ~= false,
    now_playing = get("now_playing") ~= false,
}

-- Stored state -------------------------------------------------------------------------------------------------------

local function stored(key: string, fallback: any): any
    local v = storage.get(key)
    if v == nil or type(v) ~= type(fallback) then
        return fallback
    end
    return v
end

local favourites: { [string]: boolean } = stored("favourites", {})
local playlists: { Playlist } = stored("playlists", {})
local volume: number = stored("volume", 100)
local shuffle: boolean = stored("shuffle", true)
local repeatMode: number = stored("repeat", 2) -- 1 off, 2 all, 3 one

-- The event playlists always come first.
do
    for i, e in EVENT_LISTS do
        local found = nil
        for _, p in playlists do
            if p.event == e.event then
                found = p
            end
        end
        if not found then
            table.insert(playlists, i, { name = e.name, songs = {}, event = e.event })
        end
    end
end

local function save()
    storage.set("favourites", favourites)
    storage.set("playlists", playlists)
    storage.set("volume", volume)
    storage.set("shuffle", shuffle)
    storage.set("repeat", repeatMode)
end

-- The songs ----------------------------------------------------------------------------------------------------------

local songs: { Song } = {}
local byId: { [string]: Song } = {}

local function short(s: string): string
    if #s <= NAME_MAX then
        return s
    end
    return s:sub(1, NAME_MAX - 3) .. "..."
end

-- A song's shown name: the game keeps player files as a-z 0-9 _ - ("artist_-_title"), shown here with spaces.
local function title(name: string): string
    local s = name:gsub("%.[%w]+$", ""):gsub("_", " ")
    return (s:gsub("(%a)([%w']*)", function(a, b)
        return a:upper() .. b
    end))
end

-- A name the game takes for a player file (as the game's own name_from: lower case a-z 0-9 - and _, at most 61).
local function fileName(text: string): string
    local s = text:lower():gsub("[^a-z0-9%-]", "_"):gsub("^[_%-]+", ""):sub(1, 61):gsub("[_%-]+$", "")
    return if s == "" then "song" else s
end

local function scan(): boolean
    local ok, list = pcall(files.list, "audio")
    if not ok or type(list) ~= "table" then
        return false
    end
    local now: { Song } = {}
    for _, f in list do
        -- (the name you gave the file, symbols and all, when the game keeps it: the Enhanced Menus game update)
        local given = if type(f.title) == "string" and f.title ~= "" then (f.title:gsub("^%d+%s*%-%s+", "")) else nil
        table.insert(now, { id = f.id, name = given or title(f.name) })
    end
    table.sort(now, function(a, b)
        return a.name:lower() < b.name:lower()
    end)
    local changed = #now ~= #songs
    if not changed then
        for i, s in now do
            if songs[i].id ~= s.id or songs[i].name ~= s.name then
                changed = true
                break
            end
        end
    end
    if changed then
        songs = now
        byId = {}
        for _, s in songs do
            byId[s.id] = s
        end
    end
    return changed
end

-- Playing ------------------------------------------------------------------------------------------------------------

local queue: { string } = {}
local at = 0
local current: string? = nil
local cardUntil = 0.0
local cardText = ""

local function say(text: string)
    -- (the game allows one HUD message a second per package: a second one is dropped, not an error)
    pcall(showHudMessage, "Custom Music Player", text, 3)
end

local function shuffled(list: { string }, first: string?): { string }
    local out = table.clone(list)
    for i = #out, 2, -1 do
        local j = math.random(1, i)
        out[i], out[j] = out[j], out[i]
    end
    if first then
        local k = table.find(out, first)
        if k then
            out[1], out[k] = out[k], out[1]
        end
    end
    return out
end

local function allIds(): { string }
    local ids = {}
    for _, s in songs do
        table.insert(ids, s.id)
    end
    return ids
end

-- Keeps only songs that are still in the folder.
local function present(ids: { string }): { string }
    local out = {}
    for _, id in ids do
        if byId[id] then
            table.insert(out, id)
        end
    end
    return out
end

local function playId(id: string): boolean
    local ok, played = pcall(music.play, id, { fade = 0.5 })
    if not ok or not played then
        return false
    end
    pcall(music.setVolume, volume / 100)
    current = id
    local s = byId[id]
    if s and settings.now_playing then
        cardText = short(s.name)
        cardUntil = os.clock() + CARD_FOR
    end
    ui.refresh()
    return true
end

-- Plays `list` (song ids) from `first` (or its start, shuffled when shuffle is on).
local function playList(list: { string }, first: string?, quiet: boolean?)
    list = present(list)
    if #list == 0 then
        if not quiet then
            say("No songs here yet: Add songs... in the player")
        end
        return
    end
    queue = if shuffle then shuffled(list, first) else list
    at = if first and not shuffle then (table.find(queue, first) or 1) else 1
    playId(queue[at])
end

local function step(by: number)
    if #queue == 0 then
        playList(allIds())
        return
    end
    at += by
    if at > #queue then
        if repeatMode == 1 then
            at = #queue
            pcall(music.stop, 1)
            current = nil
            ui.refresh()
            return
        end
        queue = if shuffle then shuffled(queue) else queue
        at = 1
    elseif at < 1 then
        at = #queue
    end
    if not playId(queue[at]) then
        -- (a song removed meanwhile): the next one, at most once round the queue
        table.remove(queue, at)
        if #queue > 0 then
            at -= if by > 0 then 1 else 0
            step(by)
        end
    end
end

local function previous()
    local st = music.getState()
    if st and st.position > 3 and current then
        pcall(music.seek, 0)
    else
        step(-1)
    end
end

local function playPause()
    local st = music.getState()
    if not st then
        if current then
            playId(current)
        else
            playList(allIds())
        end
    elseif st.playing then
        pcall(music.pause)
    else
        pcall(music.resume)
    end
    ui.refresh()
end

local function stop()
    pcall(music.stop, 1)
    current = nil
    ui.refresh()
end

-- When each kind of screen plays our songs.
local function eventList(event: string?): { string }?
    if not settings.event_playlists or not event then
        return nil
    end
    for _, p in playlists do
        if p.event and event:sub(1, #p.event) == p.event and #present(p.songs) > 0 then
            return p.songs
        end
    end
    return nil
end

local function startFor(state: string, event: string?)
    if state == "ride" or state == "loading" then
        if not settings.in_rides then
            stop()
            return
        end
        local list = eventList(event)
        if list then
            playList(list, nil, true)
        elseif not music.getState() then
            playList(if #queue > 0 then queue else allIds(), nil, true)
        end
    elseif state == "main_menu" or state == "menu" then
        if not settings.in_menus then
            stop()
        elseif not music.getState() then
            playList(if #queue > 0 then queue else allIds(), nil, true)
        end
    end
end

-- The menu -----------------------------------------------------------------------------------------------------------

local selected: string? = nil -- the song the Song page shows
local selectedList = 0 -- the playlist the Playlist page shows
local newName = ""
local build: () -> ()

local function clock(s: number): string
    s = math.max(0, math.floor(s))
    return string.format("%d:%02d", s // 60, s % 60)
end

local function playlistNames(): { string }
    local names = { "(choose a playlist)" }
    for _, p in playlists do
        if #names >= 64 then
            break
        end
        table.insert(names, short(p.name))
    end
    return names
end

-- A song list's items: a short id per song (list item ids are at most 64 characters, song ids can be longer).
local itemSong: { [string]: string } = {}
local function items(ids: { string }): { Row }
    local out = {}
    for i, id in ids do
        local s = byId[id]
        if s then
            local key = "s" .. i
            itemSong[key] = id
            table.insert(out, {
                id = key,
                label = short(s.name),
                value = if id == current then "Playing" elseif favourites[id] then "Favourite" else "",
            })
        end
    end
    return out
end

local function favouriteIds(): { string }
    local out = {}
    for _, s in songs do
        if favourites[s.id] then
            table.insert(out, s.id)
        end
    end
    return out
end

function build()
    local main: { Row } = {
        {
            id = "now",
            kind = "label",
            label = "Now playing",
            get = function()
                local s = current and byId[current]
                return if s then short(s.name) else "-"
            end,
        },
        {
            id = "time",
            kind = "slider",
            label = "Time",
            description = "Move it to jump in the song.",
            min = 0,
            max = 1,
            step = 0.02,
            get = function()
                local st = music.getState()
                if not st or st.length <= 0 then
                    return 0, "0:00 / 0:00"
                end
                return st.position / st.length, clock(st.position) .. " / " .. clock(st.length)
            end,
            set = function(v: number)
                local st = music.getState()
                if st and st.length > 0 then
                    pcall(music.seek, v * st.length)
                end
            end,
        },
        {
            id = "play",
            kind = "action",
            label = "Play / pause",
            run = playPause,
        },
        { id = "next", kind = "action", label = "Next", run = function()
            step(1)
        end },
        { id = "prev", kind = "action", label = "Previous", run = previous },
        { id = "stop", kind = "action", label = "Stop", description = "The game's own music again.", run = stop },
        {
            id = "volume",
            kind = "slider",
            label = "Volume",
            min = 0,
            max = 100,
            step = 5,
            get = function()
                return volume, string.format("%d%%", volume)
            end,
            set = function(v: number)
                volume = math.clamp(math.floor(v + 0.5), 0, 100)
                pcall(music.setVolume, volume / 100)
                save()
            end,
        },
        {
            id = "shuffle",
            kind = "toggle",
            label = "Shuffle",
            get = function()
                return shuffle
            end,
            set = function(on: boolean)
                shuffle = on
                save()
            end,
        },
        {
            id = "repeat",
            kind = "choice",
            label = "Repeat",
            values = REPEATS,
            get = function()
                return repeatMode
            end,
            set = function(i: number)
                repeatMode = i
                save()
            end,
        },
        { id = "h_lib", kind = "header", label = "Your music" },
        { id = "songs", kind = "page", label = "Songs", target = "songs" },
        { id = "lists", kind = "page", label = "Playlists", target = "playlists" },
        {
            id = "add",
            kind = "action",
            label = "Add songs...",
            description = "Pick a song file to add (MP3, M4A, OGG, FLAC, WAV).",
            run = function()
                local ok, why = pcall(files.pick, { kind = "audio", title = "Add a song" }, function(...)
                    scan()
                    ui.refresh()
                end)
                if not ok then
                    say(tostring(why))
                end
            end,
        },
        {
            id = "folder",
            kind = "action",
            label = "Open the songs folder",
            description = "Songs put here show up a few seconds later if named in lower case a-z 0-9 _ - (my_song.mp3), not in subfolders.",
            run = function()
                local ok, why = pcall(files.openFolder, "audio")
                if not ok then
                    say(tostring(why))
                end
            end,
        },
    }

    local songsPage: { Row } = {
        {
            id = "list",
            kind = "list",
            label = "Songs",
            search = true,
            tabs = { { id = "all", title = "ALL" }, { id = "fav", title = "FAVOURITES" } },
            get = function()
                itemSong = {}
                return {
                    { id = "all", title = "ALL", items = items(allIds()) },
                    { id = "fav", title = "FAVOURITES", items = items(favouriteIds()) },
                }
            end,
            pick = function(tab: string, item: string)
                selected = itemSong[item]
                if selected then
                    ui.open("song")
                end
            end,
        },
    }

    local songPage: { Row } = {
        {
            id = "name",
            kind = "label",
            label = "Song",
            get = function()
                local s = selected and byId[selected]
                return if s then short(s.name) else "-"
            end,
        },
        {
            id = "play",
            kind = "action",
            label = "Play",
            run = function()
                if selected then
                    playList(allIds(), selected)
                end
            end,
        },
        {
            id = "fav",
            kind = "toggle",
            label = "Favourite",
            get = function()
                return selected ~= nil and favourites[selected] == true
            end,
            set = function(on: boolean)
                if selected then
                    favourites[selected] = if on then true else nil
                    save()
                end
            end,
        },
        {
            id = "addto",
            kind = "choice",
            label = "Add to a playlist",
            values = playlistNames(),
            get = function()
                return 1
            end,
            set = function(i: number)
                local p = playlists[i - 1]
                if p and selected and not table.find(p.songs, selected) then
                    table.insert(p.songs, selected)
                    save()
                    say("Added to " .. p.name)
                end
                ui.refresh()
            end,
        },
        {
            id = "rename",
            kind = "text",
            label = "Rename",
            maxLength = 64,
            get = function()
                local s = selected and byId[selected]
                return if s then s.name else ""
            end,
            set = function(text: string)
                local s = selected and byId[selected]
                if not s or text == "" or text == s.name then
                    return
                end
                local ok, newId = pcall(files.rename, s.id, fileName(text))
                if ok and type(newId) == "string" then
                    -- The favourite and the playlists follow the song to its new id.
                    local old = s.id
                    if favourites[old] then
                        favourites[old] = nil
                        favourites[newId] = true
                    end
                    for _, p in playlists do
                        local k = table.find(p.songs, old)
                        if k then
                            p.songs[k] = newId
                        end
                    end
                    if current == old then
                        current = newId
                    end
                    selected = newId
                    save()
                    scan()
                else
                    say("Not renamed: " .. tostring(newId))
                end
                ui.refresh()
            end,
        },
        {
            id = "remove",
            kind = "action",
            label = "Remove the song",
            description = "Deletes the song file from the songs folder.",
            confirm = "Remove this song from your songs folder?",
            run = function()
                local s = selected and byId[selected]
                if not s then
                    return
                end
                if current == s.id then
                    stop()
                end
                local ok, why = pcall(files.remove, s.id)
                if ok then
                    favourites[s.id] = nil
                    save()
                    scan()
                    ui.open("songs")
                else
                    say("Not removed: " .. tostring(why))
                end
            end,
        },
    }

    local listsPage: { Row } = {
        {
            id = "lists",
            kind = "list",
            label = "Playlists",
            get = function()
                local out = {}
                for i, p in playlists do
                    table.insert(out, {
                        id = "p" .. i,
                        label = short(p.name),
                        value = string.format("%d songs", #present(p.songs)),
                    })
                end
                return out
            end,
            pick = function(tab: string, item: string)
                selectedList = tonumber(item:sub(2)) or 0
                if playlists[selectedList] then
                    ui.open("playlist")
                end
            end,
        },
        {
            id = "newname",
            kind = "text",
            label = "New playlist's name",
            maxLength = 40,
            get = function()
                return newName
            end,
            set = function(text: string)
                newName = text
            end,
        },
        {
            id = "create",
            kind = "action",
            label = "Make the playlist",
            run = function()
                if newName == "" then
                    say("Type the new playlist's name first")
                    return
                end
                table.insert(playlists, { name = newName, songs = {} })
                newName = ""
                save()
                build()
            end,
        },
    }

    local listPage: { Row } = {
        {
            id = "name",
            kind = "label",
            label = "Playlist",
            get = function()
                local p = playlists[selectedList]
                return if p then short(p.name) else "-"
            end,
        },
        {
            id = "play",
            kind = "action",
            label = "Play the playlist",
            run = function()
                local p = playlists[selectedList]
                if p then
                    playList(p.songs)
                end
            end,
        },
        {
            id = "songs",
            kind = "list",
            label = "Its songs",
            get = function()
                itemSong = {}
                local p = playlists[selectedList]
                return items(if p then p.songs else {})
            end,
            pick = function(tab: string, item: string)
                local p = playlists[selectedList]
                local id = itemSong[item]
                if p and id then
                    playList(p.songs, id)
                end
            end,
        },
        {
            id = "drop",
            kind = "action",
            label = "Take the playing song out",
            run = function()
                local p = playlists[selectedList]
                local k = p and current and table.find(p.songs, current)
                if p and k then
                    table.remove(p.songs, k)
                    save()
                    ui.refresh()
                end
            end,
        },
        {
            id = "delete",
            kind = "action",
            label = "Delete the playlist",
            description = "The RACE IT!, TRICK IT! and SURVIVE IT! playlists stay (emptied instead).",
            confirm = "Delete this playlist? Its songs stay in your songs folder.",
            run = function()
                local p = playlists[selectedList]
                if not p then
                    return
                end
                if p.event then
                    p.songs = {}
                else
                    table.remove(playlists, selectedList)
                end
                save()
                build()
                ui.open("playlists")
            end,
        },
    }

    ui.menu({
        title = "Custom Music Player",
        description = "Your own songs in the game: the player, your songs and playlists.",
        pages = {
            { id = "player", title = "MUSIC PLAYER", subtitle = "Your songs", rows = main },
            { id = "songs", title = "SONGS", subtitle = "Pick a song for its options", rows = songsPage },
            { id = "song", title = "SONG", rows = songPage },
            { id = "playlists", title = "PLAYLISTS", rows = listsPage },
            { id = "playlist", title = "PLAYLIST", rows = listPage },
        },
    })
end

-- Wiring -----------------------------------------------------------------------------------------------------------

scan()
build()

addEventHandler("onClientSettingChange", root, function(name, value)
    settings[name] = value
    local s = game.getState()
    startFor(s.state, s.event)
end)

addEventHandler("onClientAction", root, function(action, down)
    if not down then
        return
    end
    if action == "play_pause" then
        playPause()
    elseif action == "next" then
        step(1)
    elseif action == "previous" then
        previous()
    end
end)

addEventHandler("onClientSongEnd", root, function(id)
    if id ~= current then
        return
    end
    if repeatMode == 3 then
        playId(id)
    else
        step(1)
    end
end)

addEventHandler("onClientStateChange", root, function(state, old)
    local ride = state == "ride" or state == "loading"
    local wasRide = old == "ride" or old == "loading" or old == "paused" or old == "results"
    local menus = state == "main_menu" or state == "menu"
    if (ride and not wasRide) or (menus and old ~= "main_menu" and old ~= "menu") then
        startFor(state, game.getState().event)
    end
end)

local scannedAt = 0.0
addEventHandler("onClientRender", root, function()
    local now = os.clock()
    if now - scannedAt >= RESCAN_EVERY then
        scannedAt = now
        if scan() then
            ui.refresh()
        end
    end
    -- The Now Playing card, bottom left.
    if now < cardUntil then
        local fade = math.min(1, (cardUntil - now) / 0.5)
        local a = math.floor(200 * fade)
        draw.rect(40, 600, 460, 76, tocolor(10, 14, 22, a))
        draw.rect(40, 600, 4, 76, tocolor(120, 200, 255, a))
        draw.text("NOW PLAYING", 58, 610, tocolor(120, 200, 255, a), { size = 18 })
        draw.text(cardText, 58, 636, tocolor(255, 255, 255, math.floor(255 * fade)), { size = 24, shadow = true })
    end
end)

do
    local s = game.getState()
    startFor(s.state, s.event)
end

print(string.format("custom-music 3.1.0: running, %d songs (Options > Mods > Custom Music Player; the drawn player needs the Enhanced Menus v2 game update)", #songs))

return true
