--[[
    Enhanced Menus (by Hydropwnix): Clean UI & Fixes, Skip Intros, Custom Event Menus, Hidden Maps and HD Icons in one
    mod. (Clean UI & Fixes is the game update itself: always on.)

    The game turns Skip Intros, Hidden Maps and HD Icons on itself when this mod is on (it looks for it by name);
    this script switches on the Custom Event Menus' menus: the character select shows the riders in 3D (their chosen
    suit and gear, the idle they do at the top of a drop), and the equipment menus show the chosen rider beside them,
    wearing whatever suit, board or gear is hovered.

    Needs the game update that comes with it (setRiderShowcase).
]]

if setRiderShowcase == nil then
    print("enhanced-menus: this game build doesn't have the Enhanced Menus: install the game update (INSTALL.bat)")
    return
end

setRiderShowcase(true)
print("enhanced-menus: on")

addEventHandler("onClientResourceStop", resourceRoot, function()
    setRiderShowcase(false)
end)
