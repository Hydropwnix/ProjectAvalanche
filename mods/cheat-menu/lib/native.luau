--!strict
--[[
    Cheat Menu v2.1.0 (Project Avalanche v0.4.3, Script API level 2) by Hydropwnix.

    The menu is a native page of the game: Options > Mods > Cheat Menu, or the pause menu's Mods in a run. Give it a
    key there (Y on the Mods list): F1 or L3 opens it the way the old versions did.

    Everything here goes through the game's own single-player switches and profile calls ([permissions] career and
    rules in resource.toml), so it needs no game update:
      - rules.set: credits.neverSpent, rewinds.unlimited, rewinds.history, rewinds.heldSpeed, mods.kept,
        gear.neverWears, store.rarityFloor. The game drops a package's rules when it stops, so the switches are kept
        in the package's storage and put back each time the game starts.
      - career.setCredits / career.setRiderLevel: the profile, changed in the menus only (not in a run, not online).
]]

type Row = { [string]: any }

-- The game's limits (ssx-content rules.rs, the career API).
local CREDIT_MAX = 999979999
local LEVEL_MIN, LEVEL_MAX = 1, 15
local HISTORY_GAME, HISTORY_MAX = 15, 600
local SPEED_GAME, SPEED_MAX = 1, 10 -- up to 10 times the game's rewind speed, in whole steps
local RARITIES = { "Any", "Uncommon+", "Rare+", "Epic+", "Legendary" }

-- The switches and their defaults (the game's own behaviour).
local DEFAULTS: { [string]: any } = {
    ["credits.neverSpent"] = false,
    ["rewinds.unlimited"] = false,
    ["rewinds.history"] = HISTORY_GAME,
    ["rewinds.heldSpeed"] = SPEED_GAME,
    ["mods.kept"] = false,
    ["gear.neverWears"] = false,
    ["store.rarityFloor"] = 0,
}
local ORDER = {
    "credits.neverSpent",
    "rewinds.unlimited",
    "rewinds.history",
    "rewinds.heldSpeed",
    "mods.kept",
    "gear.neverWears",
    "store.rarityFloor",
}

local function say(text: string)
    -- (the game allows one HUD message a second per package: a second one is dropped, not an error)
    pcall(showHudMessage, "Cheat Menu", text, 3)
end

-- The switches as the player left them (package storage), else the defaults.
local wanted: { [string]: any } = {}
do
    local saved = storage.get("rules")
    for _, name in ORDER do
        local v = if type(saved) == "table" then (saved :: any)[name] else nil
        wanted[name] = if v ~= nil and type(v) == type(DEFAULTS[name]) then v else DEFAULTS[name]
    end
    -- (a speed saved by v2.1's first build, in halves: the nearest whole one)
    wanted["rewinds.heldSpeed"] =
        math.clamp(math.floor((wanted["rewinds.heldSpeed"] :: number) + 0.5), SPEED_GAME, SPEED_MAX)
end

local function save()
    storage.set("rules", wanted)
end

-- Sets one switch in the game; false and a reason when the game refuses it (online, or a value out of range).
local function apply(name: string): (boolean, string?)
    local ok, why = rules.set(name, wanted[name])
    return ok, why
end

-- True when the game took it (told on the HUD when it didn't).
local function change(name: string, value: any): boolean
    local before = wanted[name]
    wanted[name] = value
    local ok, why = apply(name)
    if ok then
        save()
    else
        wanted[name] = before
        say("Not changed: " .. (why or "refused"))
    end
    ui.refresh()
    return ok
end

-- Puts every switch back (at the start, and again when a network session ends: the game refuses rules online).
local function applyAll()
    for _, name in ORDER do
        if wanted[name] ~= DEFAULTS[name] then
            local ok, why = apply(name)
            if not ok then
                print("cheat-menu: " .. name .. " not set: " .. tostring(why))
            end
        end
    end
end

-- The profile ------------------------------------------------------------------------------------------------------

local function profile(): Profile?
    return career.getProfile()
end

local function credits(): number
    local p = profile()
    return if p then p.credits else 0
end

local function fmt(n: number): string
    local s = tostring(math.floor(n))
    local out = s:reverse():gsub("(%d%d%d)", "%1,"):reverse()
    return (out:gsub("^,", ""))
end

-- A profile write, told on the HUD when the game refuses it (in a run, online).
local function write(id: number?, why: string?, done: string)
    if id then
        say(done)
    else
        say("Not changed: " .. (why or "refused"))
    end
end

-- (in the character select's order: Zoe first, Retro Eddie last; any other rider after them)
local RIDER_ORDER = {
    "zoe", "alex", "elise", "kaori", "tane", "moby", "mac", "psymon", "tyler", "griff", "eddie", "travis",
    "dlczoe", "dlcelise", "dlckaori", "dlcmoby", "dlcmac", "dlcpsymon", "dlceddie",
}

-- Each word of a rider's name capitalised; a retro rider (`dlceddie` and the like) as "Retro Eddie".
local function riderName(r: any): string
    local shown = r.name or r.id
    local base = string.match(string.lower(r.id or ""), "^dlc[_ ]?(%a+)$")
    if base and not string.find(string.lower(shown), "retro") then
        shown = "retro " .. base
    end
    return (string.gsub(shown, "(%a)([%w']*)", function(first, rest)
        return string.upper(first) .. rest
    end))
end

local function place(r: any): number
    local id = string.lower(r.id or "")
    if id == "ty" then
        id = "tyler"
    end
    return table.find(RIDER_ORDER, id) or (#RIDER_ORDER + 1)
end

-- The rider list: "All Riders", then the profile's riders in the character select's order.
local riderIds: { string } = {}
local riderNames: { string } = { "All Riders" }
local pick = 1
local level = LEVEL_MAX

local function readRiders(): boolean
    local p = profile()
    if not p then
        return false
    end
    local list = table.clone(p.riders)
    local at = {}
    for i, r in list do
        at[r] = i
    end
    table.sort(list, function(a, b)
        local pa, pb = place(a), place(b)
        if pa ~= pb then
            return pa < pb
        end
        return at[a] < at[b]
    end)
    local ids, names = {}, { "All Riders" }
    for _, r in list do
        if #names >= 64 then
            break
        end
        table.insert(ids, r.id)
        table.insert(names, riderName(r))
    end
    local changed = #ids ~= #riderIds
    for i, name in names do
        if riderNames[i] ~= name then
            changed = true
        end
    end
    for i, id in ids do
        if riderIds[i] ~= id then
            changed = true
        end
    end
    riderIds, riderNames = ids, names
    if pick > #riderNames then
        pick = 1
    end
    return changed
end

local function riderLevel(id: string): number?
    local p = profile()
    if not p then
        return nil
    end
    for _, r in p.riders do
        if r.id == id then
            return r.level
        end
    end
    return nil
end

local function setLevels()
    if pick == 1 then
        local n = 0
        for _, id in riderIds do
            local ok = career.setRiderLevel(id, level)
            if ok then
                n += 1
            else
                break
            end
        end
        if n == 0 then
            local _, why = career.setRiderLevel(riderIds[1], level)
            say("Not changed: " .. (why or "no riders"))
        else
            say(string.format("%d riders set to level %d", n, level))
        end
    else
        local id, why = career.setRiderLevel(riderIds[pick - 1], level)
        write(id, why, string.format("%s set to level %d", riderNames[pick], level))
    end
end

-- The menu -----------------------------------------------------------------------------------------------------------

local build: () -> ()

local function toggle(id: string, rule: string, label: string, description: string): Row
    return {
        id = id,
        kind = "toggle",
        label = label,
        description = description,
        get = function()
            return wanted[rule] == true
        end,
        set = function(on: boolean)
            if change(rule, on) then
                say(label .. (if on then " On" else " Off"))
            end
        end,
    }
end

function build()
    local rows: { Row } = {
        { id = "h_credits", kind = "header", label = "Credits" },
        {
            id = "credits",
            kind = "number",
            label = "Credits",
            description = "Your bank. Changed in the menus only (not in a run, not online).",
            min = 0,
            max = CREDIT_MAX,
            step = 1000,
            get = function()
                return credits()
            end,
            set = function(v: number)
                local id, why = career.setCredits(math.clamp(math.floor(v), 0, CREDIT_MAX))
                write(id, why, "Credits set to " .. fmt(v))
            end,
        },
        toggle(
            "infinite",
            "credits.neverSpent",
            "Infinite Credits",
            "Buying never takes credits from your bank. Credits you earn are still added."
        ),

        { id = "h_runs", kind = "header", label = "Runs" },
        toggle(
            "rewind",
            "rewinds.unlimited",
            "Unlimited Rewind",
            "Rewind as often as you like in a run. Set how far back it goes with Rewind Length."
        ),
        {
            id = "history",
            kind = "slider",
            label = "Rewind Length",
            description = "How far back a rewind reaches: the game's 15 seconds up to 10 minutes.",
            min = HISTORY_GAME,
            max = HISTORY_MAX,
            step = 15,
            get = function()
                local s = wanted["rewinds.history"] :: number
                local text = if s < 60 then string.format("%d s", s) else string.format("%d:%02d", s // 60, s % 60)
                return s, text
            end,
            set = function(v: number)
                change("rewinds.history", math.clamp(math.floor(v / 15 + 0.5) * 15, HISTORY_GAME, HISTORY_MAX))
            end,
        },
        {
            id = "speed",
            kind = "slider",
            label = "Rewind Speed",
            description = "How fast a held rewind goes back, against the game's own speed.",
            min = SPEED_GAME,
            max = SPEED_MAX,
            step = 1,
            get = function()
                local x = math.clamp(math.floor((wanted["rewinds.heldSpeed"] :: number) + 0.5), SPEED_GAME, SPEED_MAX)
                return x, string.format("x%d", x)
            end,
            set = function(v: number)
                change("rewinds.heldSpeed", math.clamp(math.floor(v + 0.5), SPEED_GAME, SPEED_MAX))
            end,
        },
        toggle(
            "mods",
            "mods.kept",
            "Keep Mods",
            "The mods you equip for a run stay equipped and in your inventory instead of being used up."
        ),
        toggle(
            "gear",
            "gear.neverWears",
            "Unlimited Gear",
            "Wingsuit, ice axe, armour, head lamp, pulse goggles and oxygen never run out."
        ),

        { id = "h_store", kind = "header", label = "Store" },
        {
            id = "rarity",
            kind = "choice",
            label = "Rarity",
            description = "The stores only stock gear of this rarity or better.",
            values = RARITIES,
            get = function()
                return (wanted["store.rarityFloor"] :: number) + 1
            end,
            set = function(i: number)
                if change("store.rarityFloor", i - 1) then
                    say("Rarity: " .. RARITIES[i])
                end
            end,
        },

        { id = "h_riders", kind = "header", label = "Rider Levels" },
        {
            id = "rider",
            kind = "choice",
            label = "Rider",
            description = "The rider whose level to change, or all of them.",
            values = riderNames,
            get = function()
                return pick
            end,
            set = function(i: number)
                pick = i
                if i > 1 then
                    level = riderLevel(riderIds[i - 1]) or level
                end
                ui.refresh()
            end,
        },
        {
            id = "level",
            kind = "number",
            label = "Level",
            description = "The level, 1 to 15. Set Level sets it. A rider set lower can buy the levels above again.",
            min = LEVEL_MIN,
            max = LEVEL_MAX,
            step = 1,
            get = function()
                return level
            end,
            set = function(v: number)
                level = math.clamp(math.floor(v), LEVEL_MIN, LEVEL_MAX)
            end,
        },
        {
            id = "apply_level",
            kind = "action",
            label = "Set Level",
            description = "Sets the rider's level (in the menus only, not in a run or online).",
            run = function()
                if #riderIds == 0 then
                    say("No single-player profile here")
                    return
                end
                setLevels()
                ui.refresh()
            end,
        },
    }
    ui.menu({
        title = "Cheat Menu",
        description = "Single-player cheats: credits, rewinds, mods, gear, the store and rider levels.",
        pages = {
            { id = "main", title = "CHEAT MENU", subtitle = "Single Player Only", rows = rows },
        },
    })
end

-- Wiring -----------------------------------------------------------------------------------------------------------

readRiders()
build()
applyAll()

local wasOnline = game.getState().session

addEventHandler("onClientStateChange", root, function(state, old)
    -- The profile can change (another profile picked, a rider unlocked): the rider list follows it in the menus.
    if state == "main_menu" or state == "menu" then
        if readRiders() then
            build()
        end
    end
    -- Back from a network session (rules are refused there): the switches again.
    local online = game.getState().session
    if wasOnline and not online then
        applyAll()
    end
    wasOnline = online
end)

print("cheat-menu 2.1.0: running (Options > Mods > Cheat Menu)")

return true
