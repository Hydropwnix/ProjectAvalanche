--!strict
--[[
    The keys the drawn menus hold while open (the arrows, Enter, Backspace, the gamepad's buttons, the mouse: the game's
    captureMenuKeys, v0.4.4). The game keeps one switch for the whole mod, and the cheat menu and the music player are
    both of it: the keys stay held while either is open, so one opening as the other closes never lets them go.

    v0.4.4 as it is gives them in its menus only, not in a run or on the pause menu (the Enhanced Menus game update
    does there too), and not for a gamepad's press. A menu opened where they aren't given has its own keys, which the
    game doesn't read: [ ] to move, , . to change, / to choose and \ to go back.
]]

local C = {}

local held: { [string]: boolean } = {}
local given = false

-- A key of a run's own menu keys as the key it stands for.
local OWN: { [string]: string } = {
    ["["] = "up", ["]"] = "down", [","] = "left", ["."] = "right", ["/"] = "enter", ["\\"] = "bksp",
}

-- The keys the game reads, not a menu's while the game has them.
local GAMES: { [string]: boolean } = {}
for _, k in {
    "up", "down", "left", "right", "enter", "bksp", "space", "dp_up", "dp_down", "dp_left", "dp_right", "pad_a",
    "pad_b", "pad_x", "pad_y", "pad_lb", "pad_rb", "pad_view", "pad_menu", "mouse1", "mouse2", "mouse3", "wheel_up",
    "wheel_dn",
} do
    GAMES[k] = true
end

-- The keys an open menu's hints show: its own while the game has the others.
function C.hints(keys: { [string]: string }): { [string]: string }
    if given then
        return keys
    end
    return { up = "[", down = "]", decrease = ",", increase = ".", select = "/", back = "\\", toggle = keys.toggle }
end

-- `owner`'s menu opens (true) or closes: whether the keys are the mod's now.
function C.set(owner: string, on: boolean): boolean
    held[owner] = if on then true else nil
    local want = next(held) ~= nil
    local ok, got = pcall(captureMenuKeys, want)
    given = want and ok and got ~= false
    return given
end

-- Whether the game took the keys back (a pop-up, a run starting, Escape): the open menu closes.
function C.lost(): boolean
    if not given then
        return false
    end
    local ok, got = pcall(captureMenuKeys, true)
    given = ok and got ~= false
    return not given
end

-- What a key is to an open menu: itself while the keys are the mod's; else one of the menu's own keys as what it
-- stands for, and none for a key the game reads.
function C.key(key: string, down: boolean): string?
    if not given and down and OWN[key] and next(held) ~= nil then
        -- (opened as a movie or a pop-up was up, say: asked for again with each press)
        local ok, got = pcall(captureMenuKeys, true)
        given = ok and got ~= false
        return OWN[key]
    end
    if given then
        return key
    end
    return OWN[key] or (if GAMES[key] then nil else key)
end

return C
