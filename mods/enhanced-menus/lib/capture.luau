--!strict
--[[
    The keys the drawn menus hold while open (the arrows, Enter, Backspace: the Enhanced Menus game update's
    captureMenuKeys). The game keeps one switch for the whole mod, and the cheat menu and the music player are both of
    it: the keys stay held while either is open, so one opening as the other closes never lets them go.
]]

local held: { [string]: boolean } = {}

return function(owner: string, on: boolean)
    held[owner] = if on then true else nil
    if captureMenuKeys then
        pcall(captureMenuKeys, next(held) ~= nil)
    end
end
