--!strict
--[[
    The drawn menu of v1.x (Project Avalanche v0.4.2) on v0.4.3's Script API level 2: the calls it made of the old
    game build (getScreen's old fields, isMainMenu, isPaused, isMultiplayer, playMenuSound) made of the level-2 ones
    (getScreen, game.getState, playSound). The keys it needs (the arrows, Enter, the gamepad's buttons) and
    captureMenuKeys come with the Enhanced Menus v2 game update.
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

-- The game's main menu (Project Avalanche's own, "avahub", where v1.x showed the menu's shortcut);
-- also a run's results screen: where the shortcut hints show.
function C.isMainMenu(): boolean
    local s = state()
    return s ~= nil and (s.state == "main_menu" or (s.state == "menu" and s.view == "avahub") or s.state == "results")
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

-- A network session (a server's, or joining one): the cheats are single player only.
function C.isMultiplayer(): boolean
    local s = state()
    return s ~= nil and s.session == true
end

function C.playMenuSound(kind: string): boolean
    local ok, done = pcall(playSound, kind)
    return ok and done == true
end

return C
