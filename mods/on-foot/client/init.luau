--!strict
-- On-foot: turns on the game's rule that lets the rider off the board. It holds from the next ride on.
local told = false

local function apply()
    local ok, why = pcall(function()
        local set, reason = rules.set("rider.onFoot", true)
        if not set then
            error(reason or "the rule was refused", 0)
        end
    end)
    if not ok and not told then
        told = true
        print("On-foot: this game file can't walk (it needs the On-foot game file, see README.txt): " .. tostring(why))
    end
end

-- A network session (a server's, or joining one) takes a mod's rules away: the rule goes back on when it is over.
local function online(): boolean
    local ok, s = pcall(function()
        return game.getState()
    end)
    return ok and s ~= nil and s.session == true
end

local was = online()
if not was then
    apply()
end

addEventHandler("onClientRender", root, function()
    local now = online()
    if was and not now then
        apply()
    end
    was = now
end)
