--[[
    The drawn menu's rows (v2.1, Project Avalanche v0.4.3): the settings of v2.0's Options > Mods page in the window
    of v1.x. Everything goes through the game's own single-player switches and profile calls ([permissions] career and
    rules in resource.toml):
      - rules.set: credits.neverSpent, rewinds.unlimited, rewinds.history, rewinds.heldSpeed, mods.kept,
        gear.neverWears, store.rarityFloor. The game drops a package's rules when it stops, so the switches are kept
        in the package's storage (under "rules", shared with lib/native.luau) and put back each time the game starts.
      - career.setCredits / career.setRiderLevel: the profile, changed in the menus only (not in a run, not online).
]]

local Format = require("lib/format")

-- The game's limits (ssx-content rules.rs, the career API).
local CREDIT_MAX = 999979999
local LEVEL_MIN, LEVEL_MAX = 1, 15
local HISTORY_GAME = 15
local HISTORIES = { 15, 30, 45, 60, 90, 120, 180, 240, 300, 420, 600 }
local SPEEDS = { 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 }
local RARITIES = { "Any", "Uncommon+", "Rare+", "Epic+", "Legendary" }

local DEFAULTS: { [string]: any } = {
    ["credits.neverSpent"] = false,
    ["rewinds.unlimited"] = false,
    ["rewinds.history"] = HISTORY_GAME,
    ["rewinds.heldSpeed"] = 1,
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

-- (in the character select's order: Zoe first, Retro Eddie last; any other rider after them)
local RIDER_ORDER = {
    "zoe", "alex", "elise", "kaori", "tane", "moby", "mac", "psymon", "tyler", "griff", "eddie", "travis",
    "dlczoe", "dlcelise", "dlckaori", "dlcmoby", "dlcmac", "dlcpsymon", "dlceddie",
}

local function seconds(s: number): string
    return if s < 60 then string.format("%d s", s) else string.format("%d:%02d", s // 60, s % 60)
end

return function(settings)
    local wanted: { [string]: any } = {}
    do
        local saved = storage.get("rules")
        for _, name in ORDER do
            local v = if type(saved) == "table" then (saved :: any)[name] else nil
            wanted[name] = if v ~= nil and type(v) == type(DEFAULTS[name]) then v else DEFAULTS[name]
        end
        -- (a speed saved by v2.1's first build, in halves: the nearest whole one, as the list has them)
        local speed = wanted["rewinds.heldSpeed"]
        if type(speed) == "number" then
            wanted["rewinds.heldSpeed"] = math.clamp(math.floor(speed + 0.5), SPEEDS[1], SPEEDS[#SPEEDS])
        end
    end

    local section = {}

    local function change(menu, name: string, value: any): boolean
        local before = wanted[name]
        wanted[name] = value
        local ok, why = rules.set(name, value)
        if ok then
            storage.set("rules", wanted)
            return true
        end
        wanted[name] = before
        menu:warn("Not changed: " .. (why or "refused"))
        return false
    end

    -- Every switch back in the game (at the start, and again when a network session ends: the game refuses rules
    -- online).
    function section.applyAll()
        for _, name in ORDER do
            if wanted[name] ~= DEFAULTS[name] then
                local ok, why = rules.set(name, wanted[name])
                if not ok then
                    print("enhanced-menus: cheat menu: " .. name .. " not set: " .. tostring(why))
                end
            end
        end
    end

    -- Every switch back to the game's own (Cheat Menu switched off in Options > Mods > Enhanced Menus > Settings); the
    -- choices stay in storage for when it's on again.
    function section.resetAll()
        for _, name in ORDER do
            if wanted[name] ~= DEFAULTS[name] then
                pcall(rules.set, name, DEFAULTS[name])
            end
        end
    end

    local function profile(): any
        local ok, p = pcall(career.getProfile)
        return if ok then p else nil
    end

    -- Each word of a rider's name capitalised; a retro rider (`dlceddie` and the like) as "Retro Eddie".
    local function riderName(r): string
        local shown = r.name or r.id
        local base = string.match(string.lower(r.id or ""), "^dlc[_ ]?(%a+)$")
        if base and not string.find(string.lower(shown), "retro") then
            shown = "retro " .. base
        end
        return (string.gsub(shown, "(%a)([%w']*)", function(first, rest)
            return string.upper(first) .. rest
        end))
    end

    local function place(r): number
        local id = string.lower(r.id or "")
        if id == "ty" then
            id = "tyler"
        end
        return table.find(RIDER_ORDER, id) or (#RIDER_ORDER + 1)
    end

    local function riders(): { any }
        local p = profile()
        if not p then
            return {}
        end
        local list = table.clone(p.riders)
        local at = {}
        for i, r in ipairs(list) do
            at[r] = i
        end
        table.sort(list, function(a, b)
            local pa, pb = place(a), place(b)
            if pa ~= pb then
                return pa < pb
            end
            return at[a] < at[b]
        end)
        return list
    end

    local levelPick = 1 -- 1 all riders, then the riders in the character select's order

    local function toggle(name: string, text: string, desc: string)
        return {
            kind = "toggle",
            text = text,
            desc = desc,
            get = function()
                return wanted[name] == true
            end,
            set = function(on)
                if section.menu and change(section.menu, name, on) then
                    section.menu:say(text .. (if on then " on" else " off"))
                end
            end,
        }
    end

    -- A drop-down of values (the rewind's length and speed, the store's rarity).
    local function choice(name: string, text: string, desc: string, values: { any }, label: (any) -> string)
        return {
            kind = "choice",
            text = text,
            desc = desc,
            options = function()
                local out = {}
                for _, v in values do
                    table.insert(out, label(v))
                end
                return out
            end,
            get = function()
                return table.find(values, wanted[name]) or 1
            end,
            set = function(i)
                if section.menu and values[i] ~= nil and change(section.menu, name, values[i]) then
                    section.menu:say(text .. ": " .. label(values[i]))
                end
            end,
        }
    end

    function section.rows(menu): { any }
        section.menu = menu
        local items = {}
        local function add(row)
            table.insert(items, row)
        end
        if not profile() then
            -- (the game reads the riders and items for a few seconds after it starts: the rows come once it has)
            add({ kind = "header", text = "Profile" })
            add({ kind = "label", text = "Reading your profile..." })
            add({ kind = "label", text = "Offline only: not in a server's session." })
            return items
        end

        add({ kind = "header", text = "Credits" })
        add({
            kind = "number",
            box = true,
            text = "Credits",
            min = 0,
            max = CREDIT_MAX,
            step = 1000,
            maxStep = 10000000,
            desc = "Your bank: left lower, right higher (or type it); Select sets it. In the menus only, not in a run",
            get = function()
                local p = profile()
                return if p then p.credits else nil
            end,
            apply = function(v)
                local id, why = career.setCredits(math.clamp(math.floor(v), 0, CREDIT_MAX))
                if not id then
                    return false, why or "refused"
                end
                menu:say("Credits set to " .. Format.number(v))
                return true
            end,
        })
        add(toggle("credits.neverSpent", "Infinite Credits",
            "Buying never takes credits from your bank; credits you earn are still added"))

        add({ kind = "header", text = "Runs" })
        add(toggle("rewinds.unlimited", "Unlimited Rewind",
            "Rewind as often as you like in a run (how far back it goes: Rewind Length)"))
        add(choice("rewinds.history", "Rewind Length", "How far back a rewind reaches: the game's 15 seconds up to 10 minutes",
            HISTORIES, seconds))
        add(choice("rewinds.heldSpeed", "Rewind Speed", "How fast a held rewind goes back, against the game's own speed",
            SPEEDS, function(x)
                return string.format("x%d", x)
            end))
        add(toggle("mods.kept", "Keep Mods",
            "The mods you equip for a run stay equipped and in your inventory instead of being used up"))
        add(toggle("gear.neverWears", "Unlimited Gear",
            "Wingsuit, ice axe, armour, head lamp, pulse goggles and oxygen never run out"))

        add({ kind = "header", text = "Store" })
        add(choice("store.rarityFloor", "Rarity", "The stores only stock gear of this rarity or better",
            { 0, 1, 2, 3, 4 }, function(i)
                return RARITIES[i + 1]
            end))

        add({ kind = "header", text = "Rider Levels" })
        add({
            kind = "choice",
            text = "Rider",
            desc = "The rider whose level to change, or all of them (Enter opens the list)",
            options = function()
                local names = { "All Riders" }
                for _, r in ipairs(riders()) do
                    table.insert(names, riderName(r))
                end
                return names
            end,
            get = function()
                return math.clamp(levelPick, 1, #riders() + 1)
            end,
            set = function(i)
                levelPick = i
                menu.drafts = {} -- (a level being typed was for the rider before)
                menu:resetEntry()
            end,
        })
        add({
            kind = "number",
            box = true,
            text = "Level",
            min = LEVEL_MIN,
            max = LEVEL_MAX,
            step = 1,
            maxStep = 1,
            desc = "The level, 1 to 15: left lower, right higher (or type it); Select sets it. In the menus only",
            -- The picked rider's level; for all riders, theirs if they're all at one level.
            get = function()
                local list = riders()
                if levelPick > 1 then
                    local r = list[levelPick - 1]
                    return if r then r.level else nil
                end
                local at = nil
                for _, r in ipairs(list) do
                    if at == nil then
                        at = r.level
                    elseif at ~= r.level then
                        return nil
                    end
                end
                return at
            end,
            apply = function(v)
                local list = riders()
                local pick = if levelPick > 1 then { list[levelPick - 1] } else list
                local done, why = 0, nil
                for _, r in ipairs(pick) do
                    if r then
                        local id, err = career.setRiderLevel(r.id, v)
                        if id then
                            done += 1
                        else
                            why = err
                            break
                        end
                    end
                end
                if done == 0 then
                    return false, why or "refused"
                end
                menu:say(if #pick == 1 then string.format("%s set to level %d", riderName(pick[1]), v)
                    else string.format("%d riders set to level %d", done, v))
                return true
            end,
        })
        return items
    end

    return section
end
