--[[
    Profile section: infinite credits, unlimited use of each piece of gear, unlimited rewind, keeping the mods after a
    run, and a level editor (one rider, or all of them, set to any level from 1 to 15, past the game's 10), as rows for the main
    window.

    Needs a game build with the profile API (getProfile / setCredits / setRiderLevel / setInfiniteCredits). On a
    build without it the section says so instead of failing.

    Infinite credits isn't kept in the game's save, so the mod remembers it (package storage) and turns it back on
    whenever the profile shows up without it. The credits from before it was turned on are kept too, and given
    back when it's turned off.
]]

local Format = require("lib/format")

local REFRESH_EVERY = 0.25

-- Each piece of gear's bit in setUnlimitedGear's mask, in the order the menu lists them.
local GEAR = {
    { bit = 1, name = "Wingsuit", desc = "Glide as long as you like at full lift; the wingsuit never wears out" },
    { bit = 8, name = "Head lamp", desc = "The head lamp's battery never runs down" },
    { bit = 16, name = "Pulse goggles", desc = "The pulse goggles' battery never runs down" },
    { bit = 32, name = "Oxygen tank", desc = "The oxygen tank never empties" },
    { bit = 2, name = "Ice axe", desc = "The ice axe never wears out" },
    { bit = 4, name = "Armour", desc = "Armour never wears down (with armour equipped)" },
}
local GEAR_ALL = 63
-- Not gear, but kept in the same mask (setUnlimitedGear): the game update's other switches.
local RUN = {
    { bit = 64, name = "Unlimited rewind",
      desc = "Rewind as often as you like, as far back as the run's start (hold it a while to rewind faster)" },
    { bit = 128, name = "Keep mods after a run",
      desc = "The mods you equip for a run stay equipped and in your inventory afterwards, instead of being used up" },
}
local MASK_ALL = 255

local function hasBit(mask: number, bit: number): boolean
    return math.floor(mask / bit) % 2 == 1
end

-- The gear the player switched on (kept in package storage; v0.5-0.6.1's single switch meant all of it).
local function savedGear(): number
    local m = storage.get("unlimited_gear")
    if type(m) == "number" then
        return math.clamp(math.floor(m), 0, MASK_ALL)
    end
    return if storage.get("infinite_gear") == true then GEAR_ALL else 0
end
local REAPPLY_EVERY = 1.0

return function(settings)
    local creditLimit = settings.credit_limit or 999979999
    local targetLevel = settings.target_level or 10

    local cache = nil
    local cachedAt = -1
    -- Credits earned while infinite credits were on in earlier runs of the game (the game counts only this run's,
    -- `infiniteEarnings`); kept in package storage with this run's added.
    local earnedBefore = storage.get("infinite_earnings")
    earnedBefore = if type(earnedBefore) == "number" then earnedBefore else 0
    local levelPick = 1 -- the level editor's rider: 1 all riders, then the profile's riders in order
    local reappliedAt = -1

    local function profile()
        local now = os.clock()
        if now - cachedAt >= REFRESH_EVERY then
            cache = if getProfile then getProfile() else nil
            cachedAt = now
        end
        return cache
    end

    local function invalidate()
        cachedAt = -1
    end

    local function wantInfinite(): boolean
        return storage.get("infinite_credits") == true
    end

    local function setInfinite(menu, on: boolean)
        invalidate() -- (the latest earnings)
        local p = profile()
        if not p then
            menu:warn("No single-player profile here")
            return
        end
        if on then
            if not p.infiniteCredits then
                storage.set("credits_before_infinite", p.credits)
                earnedBefore = 0
                storage.set("infinite_earnings", 0)
            end
            if not setInfiniteCredits(true) then
                menu:warn("The game refused it (on a server?)")
                return
            end
            storage.set("infinite_credits", true)
            menu:say("Infinite credits on")
        else
            -- What was earned meanwhile (the earlier runs', and this one's as the game counts it).
            local earned = earnedBefore + (if type(p.infiniteEarnings) == "number" then p.infiniteEarnings else 0)
            setInfiniteCredits(false)
            storage.set("infinite_credits", false)
            storage.set("infinite_earnings", 0)
            earnedBefore = 0
            local before = storage.get("credits_before_infinite")
            if type(before) == "number" then
                local bank = math.clamp(before + earned, 0, creditLimit)
                setCredits(bank)
                menu:say("Infinite credits off: " .. Format.number(bank) .. " credits ("
                    .. Format.number(earned) .. " earned meanwhile)")
            else
                menu:say("Infinite credits off")
            end
        end
        invalidate()
        menu:refresh()
    end

    local section = {}

    -- Keeps the numbers live, and infinite credits on across restarts. Called every frame, menu open or not.
    function section.update()
        if not getProfile then
            return
        end
        local now = os.clock()
        if now - reappliedAt < REAPPLY_EVERY then
            return
        end
        reappliedAt = now
        invalidate()
        local p = profile()
        -- `set_credits` in resource.toml: the bank set to it, once (again whenever the number there changes).
        local want = settings.set_credits
        if p and setCredits and type(want) == "number" and storage.get("credits_set") ~= want then
            local bank = math.clamp(math.floor(want), 0, creditLimit)
            local on = p.infiniteCredits or wantInfinite()
            if p.infiniteCredits then
                setInfiniteCredits(false)
            end
            setCredits(bank)
            storage.set("credits_before_infinite", bank)
            storage.set("infinite_earnings", 0)
            earnedBefore = 0
            if on then
                setInfiniteCredits(true)
            end
            storage.set("credits_set", want)
            print("avalanche-menu: credits set to " .. bank .. " (set_credits)")
            invalidate()
            p = profile()
        end
        if p and wantInfinite() and not p.infiniteCredits then
            -- (the bank as it really is first (the credits from before and what's been earned since, as kept here):
            -- the game counts from it while they're on, and saves it, not the infinite bank)
            local before = storage.get("credits_before_infinite")
            if setCredits and type(before) == "number" then
                setCredits(math.clamp(before + earnedBefore, 0, creditLimit))
            end
            setInfiniteCredits(true)
            print("avalanche-menu: infinite credits turned back on")
        end
        -- Keeps what's been earned meanwhile, for after a restart (the game's count starts again each run).
        if p and p.infiniteCredits and type(p.infiniteEarnings) == "number" then
            local total = earnedBefore + p.infiniteEarnings
            if storage.get("infinite_earnings") ~= total then
                storage.set("infinite_earnings", total)
            end
        end
        -- (the shops' Legendary-only switch is gone: every rarity again, for anyone who had it on)
        if p and setShopMinRarity and (p.shopMinRarity or 0) ~= 0 then
            setShopMinRarity(0)
        end
        if p and setMaxLevel and p.maxLevel < targetLevel then
            setMaxLevel(targetLevel)
            print("avalanche-menu: riders can reach level " .. targetLevel)
        end
        if p and setUnlimitedGear and p.unlimitedGear ~= nil then
            local want = savedGear()
            if p.unlimitedGear ~= want then
                -- (a game update from before the other switches takes only the gear's bits)
                if not pcall(setUnlimitedGear, want) then
                    pcall(setUnlimitedGear, want % (GEAR_ALL + 1))
                end
            end
        end
    end

    function section.rows(menu): { any }
        local items = {}
        local function add(row)
            table.insert(items, row)
        end

        if getProfile == nil or setInfiniteCredits == nil or setRiderLevel == nil then
            add({ kind = "header", text = "Profile" })
            add({ kind = "label", text = "This game build doesn't have profile-api.patch." })
            add({ kind = "label", text = "Build the engine with profile-api.patch (see README)." })
            return items
        end
        invalidate()
        local p = profile()
        if not p then
            add({ kind = "header", text = "Profile" })
            add({ kind = "label", text = "No single-player profile here." })
            add({ kind = "label", text = "Open the menu offline, from the game's menus or a ride." })
            return items
        end

        add({ kind = "header", text = "Credits" })
        add({
            kind = "toggle",
            text = "Infinite credits",
            desc = "Shows your credits as infinite; buying never takes any away, and what you earn is banked when it's off",
            get = function()
                local q = profile()
                return q ~= nil and q.infiniteCredits
            end,
            set = function(on)
                setInfinite(menu, on)
            end,
        })

        -- A switch for one bit of the mask (setUnlimitedGear).
        local function bitToggle(g, onText: string, offText: string)
            add({
                kind = "toggle",
                text = g.name,
                desc = g.desc,
                get = function()
                    local q = profile()
                    return q ~= nil and hasBit(q.unlimitedGear or 0, g.bit)
                end,
                set = function(on)
                    local mask = savedGear()
                    if on and not hasBit(mask, g.bit) then
                        mask += g.bit
                    elseif not on and hasBit(mask, g.bit) then
                        mask -= g.bit
                    end
                    local ok, done = pcall(setUnlimitedGear, mask)
                    if not ok then
                        menu:warn("Needs the latest game update (run INSTALL.bat)")
                    elseif done then
                        storage.set("unlimited_gear", mask)
                        invalidate()
                        menu:say(g.name .. ": " .. (if on then onText else offText))
                    else
                        menu:warn("The game refused it (on a server?)")
                    end
                end,
            })
        end

        if setUnlimitedGear == nil then
            add({ kind = "header", text = "Unlimited gear" })
            add({ kind = "label", text = "Needs the latest profile-api.patch in the game build." })
        else
            add({ kind = "header", text = "Runs" })
            for _, g in ipairs(RUN) do
                bitToggle(g, "on", "off")
            end
            add({ kind = "header", text = "Unlimited gear" })
            for _, g in ipairs(GEAR) do
                bitToggle(g, "unlimited", "normal")
            end
        end

        if setMaxLevel and p.maxLevel < targetLevel then
            setMaxLevel(targetLevel)
            invalidate()
            p = profile() or p
        end
        local level = math.min(targetLevel, if p.maxLevel > 0 then p.maxLevel else targetLevel)
        add({ kind = "header", text = "Rider levels" })
        -- The rider to change: "All riders" first, then each by name (kept while the game runs).
        -- (each word of a rider's name capitalised; a retro rider, `dlceddie` and the like, as "Retro Eddie")
        local function riderName(r)
            local shown = r.displayName
            if shown == nil or shown == "" then
                shown = r.name
            end
            local base = string.match(string.lower(shown), "^dlc[_ ]?(%a+)$")
            if base then
                shown = "retro " .. base
            end
            return (string.gsub(shown, "(%a)([%w']*)", function(first, rest)
                return string.upper(first) .. rest
            end))
        end
        -- (in the character select's order: Zoe first, Retro Eddie last; any other rider after them)
        local ORDER = {
            "zoe", "alex", "elise", "kaori", "tane", "moby", "mac", "psymon", "tyler", "griff", "eddie", "travis",
            "dlczoe", "dlcelise", "dlckaori", "dlcmoby", "dlcmac", "dlcpsymon", "dlceddie",
        }
        local function place(r)
            local name = string.lower(r.name or "")
            if name == "ty" then
                name = "tyler"
            end
            return table.find(ORDER, name) or (#ORDER + 1)
        end
        local function riders()
            local q = profile()
            if not q then
                return {}
            end
            local list = table.clone(q.riders)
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
        add({
            kind = "choice",
            text = "Rider",
            desc = "The rider whose level to change, or all of them (Enter opens the list)",
            options = function()
                local names = { "All riders" }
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
        local levelRow = {
            kind = "number",
            box = true,
            text = "Level",
            min = 1,
            max = level,
            step = 1,
            maxStep = 1,
            desc = "The level, 1 to " .. level .. ": left lower, right higher (or the arrows, or type it); Select sets it",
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
                local done = 0
                for _, r in ipairs(pick) do
                    if r and setRiderLevel(r.name, v) then
                        done += 1
                    end
                end
                if done == 0 then
                    return false, "the game refused it (on a server?)"
                end
                invalidate()
                return true
            end,
        }
        add(levelRow)
        if level < targetLevel then
            add({ kind = "label", text = "Level " .. targetLevel .. " needs the latest profile-api.patch." })
        end
        return items
    end

    return section
end
