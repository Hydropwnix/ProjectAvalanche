--[[
    Cheat Menu: the framework.

    A menu is a stack of pages. A page is a table:

        {
            id = "main",
            title = "CHEAT MENU",                 -- big title (shown uppercase)
            subtitle = "Profile editor",        -- (optional) teal line under the title
            entry = "Something else",           -- (optional) its row on the main page's MORE list
            build = function(menu) -> {Item},   -- the rows; called when the page opens and on menu:refresh()
            update = function(menu, now),       -- (optional) called every frame while the page is shown
        }

    Rows ("items") have a `kind`; every row may also have `desc`, a line shown in the strip under the panel
    while the row is selected:

        { kind = "header", text = "CREDITS" }                       -- section label, not selectable
        { kind = "label",  text = "..." }                           -- plain text, not selectable
        { kind = "action", text = "...", value = "...", run = function(menu) end }
        { kind = "page",   text = "...", page = "some-page-id" }
        { kind = "toggle", text = "...", get = function() -> boolean, set = function(value) end }
        { kind = "number", text = "...", get = function() -> number?, min = 0, max = 100,
          apply = function(value) -> (boolean, string?) }
        { kind = "choice", text = "...", options = function() -> {string}, get = function() -> index,
          set = function(index) }                                   -- a drop-down: Enter (or a click) opens its
                                                                    -- list, up / down pick, Enter takes it

    A number row with `box = true` shows its value in an input box between a left and a right arrow (clicked, they
    step the draft as decrease / increase do); with `enterMoves = true`, Enter on it goes to the next row (its apply
    button) instead of applying. { kind = "button", label = "APPLY", run = function(menu) } is a button as wide as
    an input box, at the row's right.

    `text` (and `value`, `desc`) may be functions returning a string, for rows whose text changes.

    Number rows keep a draft: increase / decrease (or typing digits) change the draft, select applies it through
    `apply`, back throws the draft away. Nothing changes in the game until select is pressed. Holding increase /
    decrease speeds up: the row's `step` (default 1,000) times 10 every HOLD_SPEEDUP seconds, up to `maxStep`.

    While the menu is open it holds the arrows, Enter and Backspace (captureMenuKeys), so the game underneath
    doesn't react to them.
]]

local Format = require("lib/format")
local Switch = require("lib/switch")

-- (v2.1: on Project Avalanche v0.4.3, the old game build's calls made of the level-2 ones: lib/compat.luau)
local Compat = require("lib/compat")
local Capture = require("lib/capture")
-- This menu among the mod's menus and other mods' (the cheat menu and the music player are both Enhanced Menus'):
-- whose overlay is open, whose shortcut hint is whose.
local OWNER = getResourceName() .. "/cheat-menu"
local getScreen, isMainMenu, playMenuSound = Compat.getScreen, Compat.isMainMenu, Compat.playMenuSound
local getMainMenu: any, drawOnTop: any = nil, nil

-- Overlays that share the menu keys (the Cheat Menu, the Custom Music Player...) are never open together:
-- one opening tells the others, which close. Each keeps its own key to open it.
local OVERLAY_OPENED = "onClientOverlayOpen"
-- And closing tells them too (the main menu's shortcut hints hide while any overlay is open).
local OVERLAY_CLOSED = "onClientOverlayClose"
-- Each frame a main menu shortcut hint is drawn, its mod says so (with its order), so the hints of the mods that are
-- there stack in the corner without gaps for ones that aren't.
local SHORTCUT_SHOWN = "onClientShortcutHint"

-- Opening, the menu slides in from the window's right edge (SLIDE_IN seconds, slowing as it arrives); closing, it slides
-- back out (SLIDE_OUT, speeding up). The distance is from where it sits to the window's edge, worked out each frame.
local SLIDE_IN, SLIDE_OUT = 0.22, 0.18

local Menu = {}
Menu.__index = Menu

-- Layout in the units of the 1280 x 720 stage the scripts draw on, after the port's own screens (assets/fe/views). The
-- window rarely is that stage: an ultrawide one shows the stage at its height with room beside it (the window runs from
-- below 0 to past 1280), a 4:3 or 16:10 one crops the stage's sides. So the menu is laid out again each frame over the
-- whole window as `getScreen` gives it: dimming all of it, against its right edge, MARGIN in, sized to its height.
-- SCALE sizes the whole menu (1 = the full-size layout; `menu_scale` in resource.toml).
local SCALE = 0.7
local MARGIN = 40

local scale = SCALE
local function px(v: number): number
    return math.floor(v * scale + 0.5)
end

-- Text sizes the game draws (draw.text takes 6 to 128).
local function fontSize(v: number): number
    return math.clamp(px(v), 6, 128)
end

local W, X, Y = 0, 0, 0
local TITLE_SIZE, SUB_SIZE, ROW_SIZE, HEAD_SIZE, HINT_SIZE = 0, 0, 0, 0, 0
local ROW_H, DESC_H, HINT_H = 0, 0, 0
-- Rows the panel shows at most (the main window's rows all fit; past that it scrolls).
local VISIBLE = 18
-- The part of the stage the window shows (stage units).
local VIEW = { left = 0, top = 0, right = 1280, bottom = 720 }

-- The full-size layout's width and its tallest (a full panel, a subtitle, the strip under it and three rows of hints).
local FULL_W, FULL_H = 380, 70 + VISIBLE * 34 + 16 + 6 + 34 + 14 + 3 * 30

-- Works out the layout for the window as it is now (it can be resized, or switched to another display mode).
local function layout()
    local view = { left = 0, top = 0, right = 1280, bottom = 720 }
    if getScreen then
        local ok, s = pcall(getScreen)
        if ok and s and s.right > s.left and s.bottom > s.top then
            -- (draw takes -4096 to 4096)
            view = {
                left = math.max(s.left, -4096),
                top = math.max(s.top, -4096),
                right = math.min(s.right, 4096),
                bottom = math.min(s.bottom, 4096),
            }
        end
    end
    VIEW = view
    local w, h = view.right - view.left, view.bottom - view.top
    -- Sized to the visible height, as the game's own screens are; smaller still if the window is too narrow or too
    -- short for it.
    local k = h / 720
    k = math.min(k, (w - MARGIN * 2) / (FULL_W * SCALE), (h - MARGIN * 2) / (FULL_H * SCALE))
    scale = SCALE * math.max(k, 0.2)
    W = px(FULL_W)
    X = math.floor(view.right - px(MARGIN / SCALE) - W)
    Y = math.floor(view.top + px(MARGIN / SCALE))
    TITLE_SIZE, SUB_SIZE, ROW_SIZE = fontSize(34), fontSize(18), fontSize(18)
    HEAD_SIZE, HINT_SIZE = fontSize(15), fontSize(15)
    ROW_H, DESC_H, HINT_H = px(34), px(34), px(22)
end

-- The port's palette: #061722 panels, #6eb7c6 teal, #c3fdf9 / #b8f3ff pale cyan, white.
local C: { [string]: number } = {}

local function initColors()
    if C.white then
        return
    end
    C = {
        backdrop = tocolor(0, 0, 0, 0x66),
        panel = tocolor(0x06, 0x17, 0x22, 0xC8),
        strip = tocolor(0x06, 0x17, 0x22, 0x8C),
        teal = tocolor(0x6E, 0xB7, 0xC6),
        tealLine = tocolor(0x6E, 0xB7, 0xC6, 0x55),
        tealGlow = tocolor(0x6E, 0xB7, 0xC6, 0x48),
        pale = tocolor(0xC3, 0xFD, 0xF9),
        title = tocolor(0xB8, 0xF3, 0xFF),
        white = tocolor(255, 255, 255),
        dim = tocolor(0xC3, 0xFD, 0xF9, 0x80),
        ink = tocolor(0x06, 0x17, 0x22),
        draft = tocolor(0xFF, 0xE0, 0x8A),
        good = tocolor(0x9C, 0xF5, 0xC0),
        bad = tocolor(0xFF, 0x8A, 0x8A),
        -- A window's thin border, and the glow's rings around a highlighted option (inner to outer).
        border = tocolor(0x9C, 0xE4, 0xF2, 0xB4),
        glowSoft = tocolor(0x8F, 0xE8, 0xF5, 0xA0),
        glow = { tocolor(0x8F, 0xE8, 0xF5, 0x70), tocolor(0x8F, 0xE8, 0xF5, 0x38), tocolor(0x8F, 0xE8, 0xF5, 0x18) },
    }
    C.switch = {
        -- (on: a bright green (lighter than the equipment menus' lit edge), glowing, its knob black: the music
        -- player's)
        on = tocolor(0x74, 0xE6, 0xB4),
        offFill = tocolor(0x06, 0x17, 0x22, 0xE0),
        offLine = tocolor(0xC3, 0xFD, 0xF9, 0x70),
        knobOn = tocolor(0x0D, 0x14, 0x1A),
        knobOff = tocolor(0xC3, 0xFD, 0xF9, 0x90),
    }
end

-- Up or down held (the arrows, the D-pad or the left stick) keeps moving through the rows (or an open drop-down's
-- options): after REPEAT_DELAY seconds, a row every REPEAT_EVERY. (The game lets every held key go when the window
-- loses the focus, so a release always comes.)
local REPEAT_DELAY, REPEAT_EVERY = 0.4, 0.08
local HOLD_SPEEDUP = 0.8
local DEFAULT_STEP, DEFAULT_MAX_STEP = 1000, 10000000
local MAX_TYPED = 10

local function resolve(v): string?
    if type(v) == "function" then
        local ok, out = pcall(v)
        return if ok and out ~= nil then tostring(out) else nil
    end
    return if v ~= nil then tostring(v) else nil
end

local function textOf(item): string
    return resolve(item.text) or ""
end

-- A choice row's options.
local function optionsOf(item): { string }
    local o = item.options
    if type(o) == "function" then
        local ok, list = pcall(o)
        o = if ok and type(list) == "table" then list else {}
    end
    return o or {}
end

local function choiceAt(item): number
    local ok, i = pcall(item.get)
    return if ok and type(i) == "number" then i else 1
end

-- This package's arrow_up / arrow_down textures (icons/*.png), `w` wide and half as tall, centred on cx, cy; a
-- plain triangle of rects when they can't be drawn.
local arrowsOk = true
local function arrow(cx: number, cy: number, w: number, up: boolean, color: number)
    local h = w / 2
    if arrowsOk then
        local ok, drawn = pcall(function()
            return draw.image(math.floor(cx - w / 2 + 0.5), math.floor(cy - h / 2 + 0.5), w, h,
                getResourceName() .. ":texture/" .. (if up then "arrow_up" else "arrow_down"), color)
        end)
        if ok and drawn ~= false then
            return
        end
        arrowsOk = false
    end
    local rows = math.max(math.floor(h / 2), 2)
    for k = 0, rows - 1 do
        local f = (if up then k else rows - 1 - k) / rows
        local half = w * 0.4 * f + 1
        draw.rect(math.floor(cx - half), math.floor(cy - h / 4 + k * (h / 2) / rows), math.floor(half * 2), math.max(math.floor(h / 2 / rows + 0.5), 1), color)
    end
end

-- A left / right arrow (arrow_left / arrow_right textures), `h` tall and half as wide, centred on cx, cy; a "<" or ">"
-- when the textures can't be drawn.
local function sideArrow(cx: number, cy: number, h: number, left: boolean, color: number)
    local w = h / 2
    if arrowsOk then
        local ok, drawn = pcall(function()
            return draw.image(math.floor(cx - w / 2 + 0.5), math.floor(cy - h / 2 + 0.5), w, h,
                getResourceName() .. ":texture/" .. (if left then "arrow_left" else "arrow_right"), color)
        end)
        if ok and drawn ~= false then
            return
        end
        arrowsOk = false
    end
    draw.text(if left then "<" else ">", cx, cy - h / 2, color, { size = math.max(math.floor(h), 6), align = "center" })
end

-- A box's outline.
local function outline(x: number, y: number, w: number, h: number, color: number)
    draw.rect(x, y, w, 1, color)
    draw.rect(x, y + h - 1, w, 1, color)
    draw.rect(x, y, 1, h, color)
    draw.rect(x + w - 1, y, 1, h, color)
end

-- A window's thin light-blue border.
local function border(x: number, y: number, w: number, h: number)
    outline(x, y, w, h, C.border)
end

-- A highlighted option, as the game's main menu highlights its options (components/MainMenuCell.swf): the cyan
-- double-line glow stretched over it (hl_lines: the cell's bitmap 1) and white smoke drifting inside it (hl_smoke:
-- bitmap 4); highlighted, it grows out from a narrow strip to its full width (the cell's 0.16, 0.75, 1 over a few
-- frames, from 3/8 of the way along). A soft teal bar instead when the pictures can't be drawn.
local HL_GROW = 0.2
local hlImages = true
-- Each highlight shown (by where it is): when it first showed, and when it was last drawn.
local hlShown: { [string]: { at: number, seen: number } } = {}
-- An option chosen (Enter, A, a click): its highlight's edge pulses out once, as a shop item's does when it's bought
-- (green, growing out from the option and fading over PULSE_TIME). `lastLit`: the highlight drawn last (the option
-- the keys or the pointer are on), the one a choice pulses.
local PULSE_TIME = 0.4
local lastLit: string? = nil
-- (whether that highlight's row is an on / off one: its choice pulses only the switch, not the row)
local lastLitSwitch = false
local pulse: { key: string, at: number }? = nil

local function startPulse()
    if lastLit then
        pulse = { key = lastLit, at = os.clock(), switch = lastLitSwitch }
    end
end

local function drawPulse(key: string, x: number, y: number, w: number, h: number, now: number, onSwitch: boolean?)
    local p = pulse
    if not p or p.key ~= key or (p.switch == true) ~= (onSwitch == true) then
        return
    end
    local e = (now - p.at) / PULSE_TIME
    if e >= 1 then
        pulse = nil
        return
    end
    local ease = 1 - (1 - e) * (1 - e)
    local d = math.floor(2 + h * 0.45 * ease + 0.5)
    local a = math.floor(0xE0 * (1 - e) ^ 1.5 + 0.5)
    local c = tocolor(0x80, 0xFF, 0xC8, a)
    outline(x - d, y - d, w + d * 2, h + d * 2, c)
    outline(x - d - 1, y - d - 1, w + d * 2 + 2, h + d * 2 + 2, c)
end

-- An on / off row's switch (as Switch.draw places it: right edge `right`, centred on `cy`, `h` tall, `w` wide)
-- when its row is the highlighted one: marks the row's highlight as a switch's, and pulses the switch if chosen.
local function switchPulse(right: number, cy: number, h: number, w: number)
    lastLitSwitch = true
    local key = lastLit
    if not key then
        return
    end
    h = math.max(math.floor(h + 0.5), 8)
    local x, y = math.floor(right - w + 0.5), math.floor(cy - h / 2 + 0.5)
    drawPulse(key, x, y, w, h, os.clock(), true)
end

local function glow(x: number, y: number, w: number, h: number)
    local now = os.clock()
    local key = math.floor(x + 0.5) .. ":" .. math.floor(y + 0.5) .. ":" .. math.floor(w + 0.5)
    lastLit, lastLitSwitch = key, false
    drawPulse(key, x, y, w, h, now)
    local st = hlShown[key]
    if st == nil or now - st.seen > 0.25 then
        st = { at = now, seen = now } -- (a newly highlighted option: it grows)
        hlShown[key] = st
        for k, v in pairs(hlShown) do
            if now - v.seen > 1 then
                hlShown[k] = nil
            end
        end
    end
    st.seen = now
    local t = math.clamp((now - st.at) / HL_GROW, 0, 1)
    -- The cell's keys: 0.16 wide about 3/8, then 0.75 about 3/8, then whole.
    local k, about
    if t < 0.5 then
        local u = t / 0.5
        k, about = 0.16 + (0.75 - 0.16) * u, 0.375
    else
        local u = (t - 0.5) / 0.5
        k, about = 0.75 + 0.25 * u, 0.375 + 0.125 * u
    end
    local cw = w * k
    local cx = x + w * about - cw / 2
    if hlImages then
        local ok = pcall(function()
            local name = getResourceName() .. ":texture/"
            -- The glow's lines sit a little outside the option, as the cell's 60-high glow does round its 60 rows.
            if draw.image(cx, y - h * 0.08, cw, h * 1.16, name .. "hl_lines", C.white) == false then
                error("no highlight textures")
            end
            -- Two puffs drifting slowly right, fading in and out so they never show an edge.
            for i = 0, 1 do
                local f = (now * 0.09 + i * 0.5) % 1
                local a = math.sin(math.pi * f)
                local sw, sh = cw * 0.42, h * 0.62
                local sx = cx + (cw - sw) * f
                draw.image(sx, y + (h - sh) / 2, sw, sh, name .. "hl_smoke", tocolor(255, 255, 255, math.floor(70 * a)))
            end
        end)
        if ok then
            return
        end
        hlImages = false
    end
    draw.rect(cx, y, cw, h, C.tealGlow)
end

local function selectable(item): boolean
    return item.kind ~= "label" and item.kind ~= "header"
end

-- The key names the game uses, as shown on a key cap.
local KEY_CAPS = {
    insert = "INS", pause = "PAUSE", scroll = "SCRL", num_add = "NUM+", num_sub = "NUM-", num_mul = "NUM*",
    num_div = "NUM/", num_dec = "NUM.", bksp = "BACKSPACE",
    dp_up = "D-PAD", dp_down = "D-PAD", dp_left = "D-PAD", dp_right = "D-PAD", pad_a = "A", pad_b = "B", pad_x = "X",
    pad_y = "Y", pad_lb = "LB", pad_rb = "RB", pad_view = "VIEW", pad_menu = "MENU", pad_ls = "L3", pad_rs = "R3",
}

-- A PlayStation controller's names for the buttons, shown while one is the controller last pressed (Sony's, or the
-- Xbox one Steam or DS4Windows make of it: the game's `ui.getPad`).
local PS_CAPS = {
    pad_a = "CROSS", pad_b = "CIRCLE", pad_x = "SQUARE", pad_y = "TRIANGLE", pad_lb = "L1", pad_rb = "R1",
    pad_view = "SHARE", pad_menu = "OPTIONS",
}

local function playStation(): boolean
    local ok, pad = pcall(ui.getPad)
    return ok and pad ~= nil and pad.kind == "playstation"
end

-- A gamepad's keys (the D-pad, which the left stick drives too, and the buttons).
local function isPad(key: string): boolean
    return key:sub(1, 3) == "dp_" or key:sub(1, 4) == "pad_"
end

local function cap(key: string): string
    local a, b = key:match("^([^+]+)%+([^+]+)$")
    if a and b then
        return cap(a) .. "+" .. cap(b) -- (a chord: L3+R3)
    end
    local named = (playStation() and PS_CAPS[key]) or KEY_CAPS[key]
    if named then
        return named
    end
    local num = key:match("^num_(%d)$")
    if num then
        return "NUM" .. num
    end
    return string.upper(key)
end

-- Rough width of DIN Mittelschrift text (no measuring call exists): about half the size per character.
local function textWidth(s: string, size: number): number
    return #s * size * 0.5
end

-- How many characters of text `size` fit in `width`.
local function fits(width: number, size: number): number
    return math.max(math.floor(width / (size * 0.5)), 4)
end

-- `s` broken at spaces into lines of at most `max` characters, at most `most` lines (the last one clipped).
local function wrap(s: string, max: number, most: number): { string }
    local lines, line = {}, ""
    for word in s:gmatch("%S+") do
        local joined = if line == "" then word else line .. " " .. word
        if #joined <= max or line == "" then
            line = joined
        else
            table.insert(lines, line)
            line = word
        end
    end
    if line ~= "" then
        table.insert(lines, line)
    end
    if #lines > most then
        local rest = table.concat(lines, " ", most)
        for i = #lines, most, -1 do
            lines[i] = nil
        end
        lines[most] = Format.clip(rest, max)
    end
    for i, l in ipairs(lines) do
        lines[i] = Format.clip(l, max)
    end
    return lines
end

function Menu.new(settings)
    initColors()
    if type(settings.menu_scale) == "number" then
        SCALE = math.clamp(settings.menu_scale, 0.3, 1.5)
    end
    local self = setmetatable({}, Menu)
    self.isOpen = false
    self.pages = {} -- id -> page
    self.order = {} -- page ids in registration order
    self.stack = {} -- open pages: { page, items, cursor, scroll }
    self.drafts = {} -- "page:row" -> draft value (survives page rebuilds)
    self.typed = "" -- digits typed on the current number row
    self.status = nil -- { text, color, untilTime }
    self.holdStart = nil -- when increase / decrease went down (for the speed-up)
    self.keys = {} -- key name -> action
    self.keyFor = {} -- action -> its first keyboard key (shown in the hints)
    self.padFor = {} -- action -> its first gamepad key (shown in the hints after a gamepad press)
    self.usingPad = false
    self.hits = {} -- the shown page's clickable rows (the mouse)
    self.widgets = {} -- the shown page's other clickable parts: { x, y, w, h, run }
    self.dropdown = nil -- an open drop-down: { item, at, scroll }
    self.boxes = {} -- a choice row's box as drawn: item -> { x, y, w, h }
    self.lastMouse = nil -- where the cursor was last frame (a move picks the row under it)
    self.overlay = nil -- the resource whose overlay is open (this one's or another's)
    self.lastCursor = nil -- the cursor at the last shortcut hint (a mouse move shows the keyboard's key)
    pcall(addEvent, OVERLAY_OPENED)
    pcall(addEventHandler, OVERLAY_OPENED, root, function(who)
        self.overlay = who
        self.overlayAt = os.clock()
        if who ~= OWNER and self.isOpen then
            -- (switched to another mod's menu: its backdrop takes over, so this one's isn't faded out under it)
            self.handedOff = true
            self:close()
        end
    end)
    self.shortcuts = {} -- other mods' shortcut hints: name -> { order, at, wide } (wide: its width at scale 1)
    pcall(addEvent, SHORTCUT_SHOWN)
    pcall(addEventHandler, SHORTCUT_SHOWN, root, function(who, order, wide)
        if who ~= OWNER and type(order) == "number" then
            local w = if type(wide) == "number" then wide else nil
            self.shortcuts[who] = { order = order, at = os.clock(), wide = w }
        end
    end)
    pcall(addEvent, OVERLAY_CLOSED)
    pcall(addEventHandler, OVERLAY_CLOSED, root, function(who)
        if self.overlay == who then
            self.overlay = nil
        end
    end)
    self.chords = {} -- "pad_ls+pad_rs" -> action: both sticks clicked together
    self.sticks = {} -- a stick held: { both = the other went down while it was }
    for action, keys in pairs(settings.keys or {}) do
        for _, k in ipairs(keys) do
            if k:find("+", 1, true) then
                self.chords[k] = action
            else
                self.keys[k] = action
            end
            local which = if isPad(k) then self.padFor else self.keyFor
            if which[action] == nil then
                which[action] = k
            end
        end
    end
    return self
end

-- Pages -----------------------------------------------------------------------------------------------------------

function Menu:register(page)
    assert(type(page.id) == "string", "a page needs an id")
    assert(type(page.build) == "function", "a page needs a build function")
    if self.pages[page.id] == nil then
        table.insert(self.order, page.id)
    end
    self.pages[page.id] = page
end

function Menu:registered()
    local out = {}
    for _, id in ipairs(self.order) do
        table.insert(out, self.pages[id])
    end
    return out
end

local function firstSelectable(items, from: number, dir: number): number?
    local i = from
    while i >= 1 and i <= #items do
        if selectable(items[i]) then
            return i
        end
        i += dir
    end
    return nil
end

function Menu:current()
    return self.stack[#self.stack]
end

function Menu:build(frame)
    local ok, items = pcall(frame.page.build, self)
    if not ok then
        print("enhanced-menus: cheat menu: page " .. frame.page.id .. " failed to build: " .. tostring(items))
        items = { { kind = "label", text = "This page failed to build (see the game log)." } }
    end
    frame.items = items
    frame.cursor = firstSelectable(items, math.clamp(frame.cursor or 1, 1, math.max(#items, 1)), 1)
        or firstSelectable(items, #items, -1)
        or 1
end

function Menu:push(id: string)
    local page = self.pages[id]
    if page == nil then
        self:warn("No page named " .. id)
        return
    end
    for k in pairs(self.drafts) do
        if k:sub(1, #id + 1) == id .. ":" then
            self.drafts[k] = nil
        end
    end
    local frame = { page = page, items = {}, cursor = 1, scroll = 0 }
    self:build(frame)
    table.insert(self.stack, frame)
    self:resetEntry()
end

function Menu:pop()
    if #self.stack > 1 then
        table.remove(self.stack)
        self:resetEntry()
        self:refresh()
    else
        self:close()
    end
end

-- Rebuilds the shown page (after a change, or when its data may have moved).
function Menu:refresh()
    local frame = self:current()
    if frame then
        self:build(frame)
    end
end

local function capture(on: boolean): boolean
    return Capture.set(OWNER, on)
end

function Menu:open(first: string?)
    local keys = capture(true)
    if not keys and self.usingPad then
        -- (v0.4.4 as it is gives no menu its keys for a gamepad's press)
        capture(false)
        pcall(showHudMessage, "Cheat Menu", "Press F1 on the keyboard, in the menus, then use your controller.", 4)
        return
    end
    local now = os.clock()
    -- Reopened while still sliding out: carry on from where it is.
    local e = if self.closedAt then self:slide(now) else 0
    self.openedAt = now - (1 - (1 - e) ^ (1 / 3)) * SLIDE_IN
    self.closedAt = nil
    -- Switched to from another mod's open menu: the backdrop at its full darkness at once (that one's goes as this
    -- one's comes, so the screen stays as dark as with one menu open).
    self.handoff = self.overlay ~= nil and self.overlay ~= OWNER
    self.handedOff = false
    self.overlay = OWNER
    pcall(triggerEvent, OVERLAY_OPENED, root, OWNER)
    -- Drawn over every other mod from now on, so it slides in on top of a menu sliding out (the Enhanced Menus game
    -- update's draw.toFront; each mod otherwise draws over the ones loaded before it).
    if (draw :: any).toFront then
        pcall((draw :: any).toFront)
    end
    self.isOpen = true
    self.stack = {}
    self.drafts = {}
    self:push(first or "main")
end

function Menu:close()
    self.dropdown = nil
    if self.isOpen then
        if self.overlay == OWNER then
            self.overlay = nil
        end
        pcall(triggerEvent, OVERLAY_CLOSED, root, OWNER)
        -- (the pages stay until it has slid out: render clears them)
        self.closedAt = os.clock()
    end
    self.isOpen = false
    self.hits, self.panel, self.lastMouse = {}, nil, nil
    capture(false)
    if self.closedAt == nil then
        self.stack = {}
    end
    self.drafts = {}
    self.holdStart = nil
    self:resetEntry()
end

function Menu:toggle()
    if self.isOpen then
        self:close()
    else
        self:open()
    end
end

function Menu:say(text: string, color: number?, seconds: number?)
    self.status = { text = text, color = color or C.good, untilTime = os.clock() + (seconds or 3) }
end

function Menu:warn(text: string)
    self:say(text, C.bad, 5)
end

function Menu:resetEntry()
    self.typed = ""
end

-- Input -----------------------------------------------------------------------------------------------------------

function Menu:selected()
    local frame = self:current()
    return frame and frame.items[frame.cursor]
end

function Menu:move(dir: number)
    local frame = self:current()
    if not frame then
        return
    end
    -- Digits typed on a number row stay as its draft when the cursor leaves it (for its apply button).
    local here = frame.items[frame.cursor]
    if here and here.kind == "number" and self.typed ~= "" then
        self:setDraft(here, math.clamp(tonumber(self.typed) or 0, here.min or 0, here.max or math.huge))
    end
    local i = frame.cursor + dir
    while i >= 1 and i <= #frame.items and not selectable(frame.items[i]) do
        i += dir
    end
    if i >= 1 and i <= #frame.items then
        frame.cursor = i
        frame.free = false
        self:resetEntry()
    end
end

-- A stable name for a row of the shown page, so drafts survive the page being rebuilt.
function Menu:keyOf(item): string?
    local frame = self:current()
    if not frame then
        return nil
    end
    for i, it in ipairs(frame.items) do
        if it == item then
            return frame.page.id .. ":" .. i
        end
    end
    return nil
end

function Menu:draftOf(item): number?
    local k = self:keyOf(item)
    return if k then self.drafts[k] else nil
end

function Menu:setDraft(item, value: number?)
    local k = self:keyOf(item)
    if k then
        self.drafts[k] = value
    end
end

local function current(item): number?
    local ok, v = pcall(item.get)
    return if ok then v else nil
end

-- The step for a held increase / decrease: the row's step, times 10 for every HOLD_SPEEDUP seconds held.
function Menu:stepFor(item): number
    local step = item.step or DEFAULT_STEP
    local held = if self.holdStart then os.clock() - self.holdStart else 0
    local times = math.floor(held / HOLD_SPEEDUP)
    return math.min(step * 10 ^ times, item.maxStep or DEFAULT_MAX_STEP)
end

function Menu:nudge(dir: number)
    local item = self:selected()
    if not item then
        return
    end
    if item.kind == "number" then
        local base = self:draftOf(item) or current(item) or 0
        local v = math.clamp(base + dir * self:stepFor(item), item.min or 0, item.max or math.huge)
        self:setDraft(item, v)
        self:resetEntry()
    elseif item.kind == "choice" then
        local n = #optionsOf(item)
        local i = math.clamp(choiceAt(item) + dir, 1, math.max(n, 1))
        if i ~= choiceAt(item) then
            pcall(item.set, i)
        end
    end
    -- (A switch changes with Enter only: left / right leave it as it is.)
end

function Menu:activate()
    local item = self:selected()
    if not item then
        return
    end
    if item.kind == "action" then
        local ok, err = pcall(item.run, self)
        if not ok then
            self:warn("Failed: " .. tostring(err))
        end
    elseif item.kind == "page" then
        self:push(item.page)
    elseif item.kind == "choice" then
        self.dropdown = { item = item, at = choiceAt(item), scroll = 0 }
    elseif item.kind == "toggle" then
        local ok, now = pcall(item.get)
        if ok then
            pcall(item.set, not now)
        end
    elseif item.kind == "button" then
        local ok, err = pcall(item.run, self)
        if not ok then
            self:warn("Failed: " .. tostring(err))
        end
    elseif item.kind == "number" then
        if item.enterMoves then
            self:move(1)
            return
        end
        self:applyNumber(item)
    end
end

-- Applies a number row's draft (or the digits typed on it) through its `apply`.
function Menu:applyNumber(item)
    local draft = self:draftOf(item)
    if self.typed ~= "" and self:selected() == item then
        draft = math.clamp(tonumber(self.typed) or 0, item.min or 0, item.max or math.huge)
    end
    if draft == nil then
        self:say("Change the value first: " .. cap(self.keyFor.decrease or "-") .. " / "
            .. cap(self.keyFor.increase or "=") .. ", or type digits", C.pale)
        return
    end
    local ok, applied, why = pcall(item.apply, draft)
    if ok and applied then
        self:setDraft(item, nil)
        self:resetEntry()
        self:say(textOf(item) .. " set to " .. Format.number(draft))
        self:refresh()
    else
        self:warn("Not applied: " .. tostring(if ok then (why or "the game refused it") else applied))
    end
end

function Menu:back()
    if self.dropdown then
        self.dropdown = nil -- (back, or a right click, shuts an open drop-down first)
        return
    end
    local item = self:selected()
    if item and (self.typed ~= "" or self:draftOf(item) ~= nil) then
        self:setDraft(item, nil)
        self:resetEntry()
        return
    end
    self:pop()
end

function Menu:type(digit: string)
    local item = self:selected()
    if not item or item.kind ~= "number" then
        return
    end
    if #self.typed < MAX_TYPED then
        self.typed = if self.typed == "0" then digit else self.typed .. digit
    end
end

-- The menus' own sounds, as the equipment menus make them (needs the game build's playMenuSound): "move" (another
-- row, a value changed), "select" (a row chosen, the menu opened) or "back" (a step back, the menu shut).
local function menuSound(kind: string)
    if playMenuSound then
        pcall(playMenuSound, kind)
    end
end

-- Where the menu stands (its page, panel, row, a dropdown's row, the row's value), to hear whether a key changed it.
function Menu:spot(): string
    local parts = { tostring(#(self.stack or {})) }
    local frame = self:current()
    if frame then
        table.insert(parts, tostring(frame.focus))
        table.insert(parts, tostring(frame.cursor))
    end
    local pane = if self.pane then self:pane() else nil
    if pane and pane ~= frame then
        table.insert(parts, tostring(pane.cursor))
    end
    -- (only tables: `dropdown` is also the menu's own function, menu:dropdown(...), where a list opens)
    local function open(v)
        return if type(v) == "table" then v else nil
    end
    local popup, dropdown, prompt = open(self.popup), open(rawget(self, "dropdown")), open(self.prompt)
    table.insert(parts, tostring(popup and popup.cursor))
    table.insert(parts, tostring(dropdown and dropdown.at))
    table.insert(parts, tostring(prompt and (prompt.pick or #(prompt.text or ""))))
    table.insert(parts, tostring(self.editing ~= nil))
    local item = self:selected()
    if item then
        if item.get then
            local ok, v = pcall(item.get)
            table.insert(parts, if ok then tostring(v) else "?")
        end
        if self.buttonAt and item.text then
            table.insert(parts, tostring(self.buttonAt[item.text]))
        end
        if self.draftOf then
            table.insert(parts, tostring(self:draftOf(item)))
        end
        table.insert(parts, self.typed or "")
    end
    return table.concat(parts, "|")
end

-- A key's action, with its sound: opening "select", shutting "back"; while open, Enter "select", Backspace "back",
-- the others "move" when they changed something.
function Menu:act(action: string)
    if action == "select" and self.isOpen then
        startPulse()
    end
    local was, spot = self.isOpen, self:spot()
    self:actNow(action)
    if self.isOpen ~= was then
        menuSound(if self.isOpen then "select" else "back")
    elseif was then
        if action == "select" or action == "back" then
            menuSound(action)
        elseif action ~= "toggle" and self:spot() ~= spot then
            menuSound("move")
        end
    end
end

function Menu:actNow(action: string)
    if action == "toggle" then
        self:toggle()
        return
    end
    if not self.isOpen then
        return
    end
    local dd = self.dropdown
    if dd then
        local n = #optionsOf(dd.item)
        if action == "up" or action == "down" then
            dd.at = ((dd.at - 1 + (if action == "up" then -1 else 1)) % math.max(n, 1)) + 1
        elseif action == "select" then
            self:pick(dd.at)
        elseif action == "back" then
            self.dropdown = nil
        end
        return
    end
    if action == "up" then
        self:move(-1)
    elseif action == "down" then
        self:move(1)
    elseif action == "increase" then
        self:nudge(1)
    elseif action == "decrease" then
        self:nudge(-1)
    elseif action == "select" then
        self:activate()
    elseif action == "back" then
        self:back()
    end
end

-- Takes the open drop-down's option `i`.
function Menu:pick(i: number)
    local dd = self.dropdown
    self.dropdown = nil
    if dd then
        local ok, err = pcall(dd.item.set, i)
        if not ok then
            self:warn(tostring(err))
        end
        self:refresh()
    end
end

-- The mouse (a game build with the script-menus patch, `getCursor`): pointing at a row picks it, a left click does
-- what Enter does (a switch flips), a right click goes back, the wheel scrolls the panel.
local MOUSE_KEYS = { mouse1 = true, mouse2 = true, mouse3 = true, wheel_up = true, wheel_dn = true }

function Menu:cursorAt(): (number?, number?)
    if not getCursor then
        return nil, nil
    end
    local ok, c = pcall(getCursor)
    if ok and c and type(c.x) == "number" and type(c.y) == "number" then
        return c.x, c.y
    end
    return nil, nil
end

function Menu:rowAt(cx: number, cy: number): number?
    for _, h in ipairs(self.hits) do
        if cx >= h.x and cx < h.x + h.w and cy >= h.y and cy < h.y + h.h then
            return h.row
        end
    end
    return nil
end

-- Whether a left click now lands on something it does (a row, a button, a drop-down's option).
function Menu:clickable(): boolean
    local cx, cy = self:cursorAt()
    if not cx then
        return false
    end
    if self.dropdown then
        return self:optionAt(cx, cy) ~= nil
    end
    for _, w in ipairs(self.widgets or {}) do
        if cx >= w.x and cx < w.x + w.w and cy >= w.y and cy < w.y + w.h then
            return true
        end
    end
    local frame = self:current()
    local row = self:rowAt(cx, cy)
    return frame ~= nil and row ~= nil and frame.items[row] ~= nil and selectable(frame.items[row])
end

-- A click, with its sound: a left click that did something "select", a right click "back".
function Menu:mouse(key: string)
    local was, spot = self.isOpen, self:spot()
    local hit = key == "mouse1" and self:clickable()
    if hit and was then
        startPulse()
    end
    self:mouseNow(key)
    if not was then
        return
    end
    if key == "mouse2" then
        menuSound("back")
    elseif key == "mouse1" and (hit or self:spot() ~= spot or not self.isOpen) then
        menuSound(if self.isOpen then "select" else "back")
    end
end

function Menu:mouseNow(key: string)
    local frame = self:current()
    if not frame then
        return
    end
    if key == "mouse2" then
        self:back()
        return
    end
    local cx, cy = self:cursorAt()
    if not cx then
        return
    end
    local dd = self.dropdown
    if dd then
        local opt = self:optionAt(cx, cy)
        if key == "mouse1" then
            if opt then
                self:pick(opt)
            else
                self.dropdown = nil -- (a click elsewhere shuts it)
            end
        elseif (key == "wheel_up" or key == "wheel_dn") and dd.box then
            local most = math.max(#optionsOf(dd.item) - dd.box.shown, 0)
            dd.scroll = math.clamp(dd.scroll + (if key == "wheel_up" then -1 else 1), 0, most)
        end
        return
    end
    if key == "mouse1" then
        for i = #self.widgets, 1, -1 do
            local w = self.widgets[i]
            if cx >= w.x and cx < w.x + w.w and cy >= w.y and cy < w.y + w.h then
                pcall(w.run, self)
                return
            end
        end
    end
    if key == "mouse1" then
        local row = self:rowAt(cx, cy)
        if row and frame.items[row] and selectable(frame.items[row]) then
            frame.cursor = row
            self:resetEntry()
            self:activate()
        end
    elseif (key == "wheel_up" or key == "wheel_dn") and self.panel then
        local p = self.panel
        if cx >= p.x and cx < p.x + p.w and cy >= p.y and cy < p.y + p.h then
            local most = math.max(#frame.items - VISIBLE, 0)
            frame.scroll = math.clamp(frame.scroll + (if key == "wheel_up" then -3 else 3), 0, most)
            frame.free = true
        end
    end
end

-- The open drop-down's option under the cursor.
function Menu:optionAt(cx: number, cy: number): number?
    local dd = self.dropdown
    local b = dd and dd.box
    if not b or cx < b.x or cx >= b.x + b.w or cy < b.y or cy >= b.y + b.h then
        return nil
    end
    local i = dd.scroll + math.floor((cy - b.y - b.pad) / b.rowH) + 1
    return if i >= 1 and i <= #optionsOf(dd.item) then i else nil
end

-- A moved cursor picks the row under it (as the arrows would).
function Menu:hover()
    local cx, cy = self:cursorAt()
    if not cx then
        return
    end
    local last = self.lastMouse
    self.lastMouse = { x = cx, y = cy }
    if last == nil or (last.x == cx and last.y == cy) then
        return
    end
    if self.dropdown then
        local opt = self:optionAt(cx, cy)
        if opt then
            self.dropdown.at = opt
        end
        return
    end
    local frame = self:current()
    local row = self:rowAt(cx, cy)
    if frame and row and row ~= frame.cursor and frame.items[row] and selectable(frame.items[row]) then
        frame.cursor = row
        self:resetEntry()
    end
end

-- Call from an onClientKey handler.
-- The sticks' clicks: L3 or R3 alone does its action as it comes back up, unless the other went down while it was held
-- (both together: L3+R3, a chord, another menu's maybe: `toggle = ["pad_ls+pad_rs"]`), so one doesn't open with the
-- other. `menu.canOpen` (optional): whether a chord may open the menu now.
local OTHER_STICK = { pad_ls = "pad_rs", pad_rs = "pad_ls" }

function Menu:stick(key: string, down: boolean)
    local other = OTHER_STICK[key]
    local st = self.sticks
    if down then
        self.usingPad = true
        if st[key] then
            return -- (a repeat)
        end
        st[key] = { both = st[other] ~= nil }
        if st[other] then
            st[other].both = true
            local chord = self.chords[key .. "+" .. other] or self.chords[other .. "+" .. key]
            if chord and (self.isOpen or chord ~= "toggle" or self.canOpen == nil or self.canOpen()) then
                self:act(chord)
            end
        end
        return
    end
    local was = st[key]
    st[key] = nil
    if was and not was.both and self.keys[key] then
        self:act(self.keys[key])
    end
end

function Menu:key(key: string, down: boolean)
    if OTHER_STICK[key] then
        self:stick(key, down)
        return
    end
    if MOUSE_KEYS[key] then
        if down then
            self.usingPad = false
        end
        if down and self.isOpen then
            self:mouse(key)
        end
        return
    end
    if down then
        self.usingPad = isPad(key)
    end
    local action = self.keys[key]
    if action == nil then
        if down and self.isOpen and #key == 1 and key:match("%d") then
            self:type(key)
        end
        return
    end
    if not down then
        if action == "increase" or action == "decrease" then
            self.holdStart = nil
        end
        if self.repeating and self.repeating.key == key then
            self.repeating = nil
        end
        return
    end
    if (action == "increase" or action == "decrease") and self.holdStart == nil then
        self.holdStart = os.clock()
    end
    -- (held, up / down step on; so do decrease / increase, on a number or a choice, its step growing as it's held)
    if action == "up" or action == "down" or action == "increase" or action == "decrease" then
        self.repeating = { key = key, action = action, at = os.clock() + REPEAT_DELAY }
    else
        self.repeating = nil
    end
    self:act(action)
end

-- Up or down still held: the next step when it's due (from render).
function Menu:repeatHeld()
    local r = self.repeating
    if r == nil then
        return
    end
    if not self.isOpen then
        self.repeating = nil
        return
    end
    local now = os.clock()
    if now >= r.at then
        r.at = now + REPEAT_EVERY
        self:act(r.action)
    end
end

-- Drawing ---------------------------------------------------------------------------------------------------------

function Menu:rowValue(item, isSel: boolean): (string?, number?)
    if item.kind == "number" then
        local now = current(item)
        if isSel and self.typed ~= "" then
            return Format.number(now) .. "  >  " .. self.typed .. "_", C.draft
        end
        local draft = self:draftOf(item)
        if draft ~= nil and draft ~= now then
            return Format.number(now) .. "  >  " .. Format.number(draft), C.draft
        end
        return Format.number(now), C.pale
    elseif item.kind == "page" then
        return ">", C.teal
    elseif item.kind == "action" then
        local v = resolve(item.value)
        if v then
            return v, C.teal
        end
    end
    return nil, nil
end

-- A key's cap drawn as a symbol: the D-pad a cross, a stick (L3, R3) its name in a round stick, a keyboard arrow key a
-- cap with its arrow; nil for the others (a cap with the key's name). `s` is the cap's height. Returns its width; with
-- `on` false it only measures.
local ARROWS = { up = "up", down = "down", left = "left", right = "right" }

-- A filled triangle pointing `dir`, `n` rows deep, its point at (cx, cy) moved back half its depth (drawn in rects).
local function arrowGlyph(cx: number, cy: number, n: number, dir: string, color: number)
    n = math.max(math.floor(n), 2)
    for i = 0, n - 1 do
        local half = (i + 1) * 0.9
        local along = i - n / 2
        if dir == "up" then
            draw.rect(math.floor(cx - half), math.floor(cy + along), math.ceil(half * 2), 1, color)
        elseif dir == "down" then
            draw.rect(math.floor(cx - half), math.floor(cy - along), math.ceil(half * 2), 1, color)
        elseif dir == "left" then
            draw.rect(math.floor(cx + along), math.floor(cy - half), 1, math.ceil(half * 2), color)
        else
            draw.rect(math.floor(cx - along), math.floor(cy - half), 1, math.ceil(half * 2), color)
        end
    end
end

-- The controller's buttons and the keyboard's keys as pictures (`icons/btn_*.png`, the music player's; the controller's
-- are Zacksly's "Xbox Series" / "PS5 Button Icons and Controls", CC BY 3.0, zacksly.itch.io): which picture, and how
-- much of its width the picture's drawing takes (its ring or its shape; the rest is clear around it).
local BUTTON_ICONS: { [string]: { name: string, wide: number, fill: number } } = {
    dp_up = { name = "btn_dpad", wide = 1, fill = 0.68 },
    dp_down = { name = "btn_dpad", wide = 1, fill = 0.68 },
    dp_left = { name = "btn_dpad", wide = 1, fill = 0.68 },
    dp_right = { name = "btn_dpad", wide = 1, fill = 0.68 },
    pad_a = { name = "btn_a", wide = 1, fill = 0.63 },
    pad_b = { name = "btn_b", wide = 1, fill = 0.63 },
    pad_x = { name = "btn_x", wide = 1, fill = 0.63 },
    pad_y = { name = "btn_y", wide = 1, fill = 0.63 },
    pad_ls = { name = "btn_ls", wide = 1, fill = 0.63 },
    pad_rs = { name = "btn_rs", wide = 1, fill = 0.63 },
    -- (the bumpers: wider keys, their outer top corner swept round)
    pad_lb = { name = "btn_lb", wide = 1.5, fill = 0.713 },
    pad_rb = { name = "btn_rb", wide = 1.5, fill = 0.713 },
    plus = { name = "btn_plus", wide = 1, fill = 0.32 }, -- (between a chord's keys)
    kb_arrows = { name = "btn_arrows", wide = 1.5, fill = 0.74 },
    -- (keyboard keys drawn as keys: Enter's hooked arrow, Backspace's long straight one on a wider key, F1 to F12)
    enter = { name = "btn_enter", wide = 1, fill = 0.66 },
    bksp = { name = "btn_bksp", wide = 1.5, fill = 0.713 },
    ["["] = { name = "btn_lbracket", wide = 1, fill = 0.66 },
    ["]"] = { name = "btn_rbracket", wide = 1, fill = 0.66 },
    ["\\"] = { name = "btn_bslash", wide = 1, fill = 0.66 },
    ["/"] = { name = "btn_slash", wide = 1, fill = 0.66 },
    ["."] = { name = "btn_period", wide = 1, fill = 0.66 },
    [","] = { name = "btn_comma", wide = 1, fill = 0.66 },
    del = { name = "btn_del", wide = 1, fill = 0.66 },
    f1 = { name = "btn_f1", wide = 1, fill = 0.66 },
    f2 = { name = "btn_f2", wide = 1, fill = 0.66 },
    f3 = { name = "btn_f3", wide = 1, fill = 0.66 },
    f4 = { name = "btn_f4", wide = 1, fill = 0.66 },
    f5 = { name = "btn_f5", wide = 1, fill = 0.66 },
    f6 = { name = "btn_f6", wide = 1, fill = 0.66 },
    f7 = { name = "btn_f7", wide = 1, fill = 0.66 },
    f8 = { name = "btn_f8", wide = 1, fill = 0.66 },
    f9 = { name = "btn_f9", wide = 1, fill = 0.66 },
    f10 = { name = "btn_f10", wide = 1, fill = 0.66 },
    f11 = { name = "btn_f11", wide = 1, fill = 0.66 },
    f12 = { name = "btn_f12", wide = 1, fill = 0.66 },
}
local buttonIconsOk = true
-- The PlayStation's pictures for the controller's buttons (`icons/btn_ps_*.png`), each the size of the one it stands
-- for; not there (an older package), the Xbox's.
local PS_ICONS: { [string]: string } = {
    pad_a = "btn_ps_cross", pad_b = "btn_ps_circle", pad_x = "btn_ps_square", pad_y = "btn_ps_triangle",
    pad_lb = "btn_ps_l1", pad_rb = "btn_ps_r1", pad_ls = "btn_ps_l3", pad_rs = "btn_ps_r3", dp_up = "btn_ps_dpad",
    dp_down = "btn_ps_dpad", dp_left = "btn_ps_dpad", dp_right = "btn_ps_dpad",
}
local psIconsOk = true

-- A key's button picture, `s` the cap's height (the picture a little taller, its drawing about as tall as a cap);
-- its width, or nil when it has none (or the pictures can't be drawn: then a drawn symbol, or its name on a cap).
local function iconCap(key: string, x: number, y: number, s: number, on: boolean, tint: number?): number?
    -- (a chord, "pad_ls+pad_rs": each key's picture, a + between, its own picture too)
    local a, b = key:match("^([^+]+)%+([^+]+)$")
    if a and b then
        local wa = iconCap(a, x, y, s, false)
        local wb = iconCap(b, x, y, s, false)
        local wp = iconCap("plus", x, y, s, false)
        if not wa or not wb or not wp then
            return nil
        end
        local gap = s * 0.08
        if on then
            if not iconCap(a, x, y, s, true, tint) then
                return nil
            end
            iconCap("plus", x + wa + gap, y, s, true, tint)
            iconCap(b, x + wa + gap * 2 + wp, y, s, true, tint)
        end
        return wa + wp + wb + gap * 2
    end
    local icon = BUTTON_ICONS[key]
    if not icon or not buttonIconsOk then
        return nil
    end
    local name = icon.name
    local ps = if psIconsOk and PS_ICONS[key] and playStation() then PS_ICONS[key] else nil
    local box = s * (if key == "kb_arrows" then 1.55 else 1.5)
    local w = box * icon.wide
    local shown = w * icon.fill
    if on then
        local function picture(file: string)
            return pcall(draw.image, math.floor(x - (w - shown) / 2), math.floor(y + (s - box) / 2),
                math.floor(w + 0.5), math.floor(box + 0.5), getResourceName() .. ":texture/" .. file, tint or C.white)
        end
        local ok, drawn = false, false
        if ps then
            ok, drawn = picture(ps)
            if not ok or drawn == false then
                psIconsOk = false
            end
        end
        if not ps or not ok or drawn == false then
            ok, drawn = picture(name)
        end
        if not ok or drawn == false then
            buttonIconsOk = false
            return nil
        end
    end
    return shown
end

local function symbolCap(key: string, x: number, y: number, s: number, size: number, on: boolean): number?
    local pictured = iconCap(key, x, y, s, on)
    if pictured then
        return pictured
    end
    if key:sub(1, 3) == "dp_" then
        -- (a D-pad: a cross, a dark dot in its middle)
        if on then
            local arm = math.max(math.floor(s / 3 + 0.5), 2)
            local mid = math.floor((s - arm) / 2 + 0.5)
            draw.rect(x, y + mid, s, arm, C.pale)
            draw.rect(x + mid, y, arm, s, C.pale)
            local dot = math.max(math.floor(arm / 3), 1)
            draw.rect(x + mid + math.floor((arm - dot) / 2), y + mid + math.floor((arm - dot) / 2), dot, dot, C.ink)
        end
        return s
    elseif key == "pad_ls" or key == "pad_rs" then
        -- (a stick: round, its name in it)
        local d = math.floor(s * 1.2 + 0.5)
        if on then
            local top = y + (s - d) / 2
            local r = d / 2
            for j = 0, d - 1 do
                local dy = j + 0.5 - r
                local half = math.sqrt(math.max(r * r - dy * dy, 0))
                if half >= 0.5 then
                    draw.rect(math.floor(x + r - half + 0.5), math.floor(top + j), math.floor(half * 2 + 0.5), 1, C.pale)
                end
            end
            local label = if key == "pad_ls" then "L3" else "R3"
            local ls = size * 0.85
            draw.text(label, x + r, top + (d - ls) / 2 - ls * 0.12, C.ink, { size = ls, align = "center" })
        end
        return d
    elseif key == "kb_arrows" then
        -- (the keyboard's arrow keys together: up above, left, down and right under it, each with its arrow)
        local c = math.max(math.floor(s / 2 + 0.5) - 1, 4)
        local gap = 1
        local w = c * 3 + gap * 2
        if on then
            local top = y + math.floor((s - (c * 2 + gap)) / 2)
            local low = top + c + gap
            local n = math.max(c * 0.4, 2)
            draw.rect(x + c + gap, top, c, c, C.pale)
            arrowGlyph(x + c + gap + c / 2, top + c / 2, n, "up", C.ink)
            for i, dir in ipairs({ "left", "down", "right" }) do
                local cx = x + (i - 1) * (c + gap)
                draw.rect(cx, low, c, c, C.pale)
                arrowGlyph(cx + c / 2, low + c / 2, n, dir, C.ink)
            end
        end
        return w
    elseif ARROWS[key] then
        -- (a keyboard arrow key: a cap with its arrow)
        local w = math.floor(s * 1.1 + 0.5)
        if on then
            draw.rect(x, y, w, s, C.pale)
            arrowGlyph(x + w / 2, y + s / 2, s * 0.42, ARROWS[key], C.ink)
        end
        return w
    end
    return nil
end

-- A hint's or a shortcut hint's name as wide as the game draws it: each capital's own width (the menus' font, Saira
-- Condensed), per 1 of draw.text's size (TEXT_EM: the font's em to the size, measured on screen), not textWidth's
-- rough guess.
local CAP_W: { [string]: number } = {
    A = 0.495, B = 0.488, C = 0.396, D = 0.495, E = 0.423, F = 0.395, G = 0.485, H = 0.521, I = 0.235, J = 0.28,
    K = 0.486, L = 0.378, M = 0.69, N = 0.524, O = 0.509, P = 0.47, Q = 0.509, R = 0.49, S = 0.442, T = 0.414,
    U = 0.509, V = 0.476, W = 0.737, X = 0.494, Y = 0.452, Z = 0.432, ["0"] = 0.477, ["1"] = 0.299, ["2"] = 0.445,
    ["3"] = 0.431, ["4"] = 0.467, ["5"] = 0.447, ["6"] = 0.474, ["7"] = 0.416, ["8"] = 0.489, ["9"] = 0.474,
    [" "] = 0.186, ["-"] = 0.3, ["&"] = 0.542, ["'"] = 0.198,
}
local TEXT_EM = 1.3
local function capsWidth(s: string, size: number): number
    local sum = 0
    for c in string.upper(s):gmatch(".") do
        sum += CAP_W[c] or 0.5
    end
    return sum * size * TEXT_EM
end

-- One hint: its key caps (pale boxes, dark letters) side by side, then its label, at `f` of the hint size. Returns
-- its width; with `on` false it only measures.
local function hint(x: number, y: number, keys: { string }, label: string, f: number, on: boolean): number
    local size = math.max(HINT_SIZE * f, 6)
    local x0 = x
    for i, key in ipairs(keys) do
        -- (the D-pad, a stick or an arrow key as its symbol; another key its name on a cap)
        local kw = symbolCap(key, x, y, HINT_H * f, size, on)
        if not kw then
            local k = cap(key)
            kw = math.max(textWidth(k, size) + px(10) * f, px(22) * f)
            if on then
                draw.rect(x, y, kw, HINT_H * f, C.pale)
                draw.text(k, x + kw / 2, y + px(2) * f, C.ink, { size = size, align = "center" })
            end
        end
        x += kw + (if i < #keys then px(4) * f else px(8) * f)
    end
    if label ~= "" then
        if on then
            draw.text(label, x, y + px(2) * f, C.white, { size = size })
        end
        x += capsWidth(label, size)
    end
    return x - x0
end

-- The hints for the keys in use (the gamepad's after a gamepad press).
function Menu:hintList(): { { keys: { string }, label: string } }
    local pad = self.usingPad and next(self.padFor) ~= nil
    local k = Capture.hints(if pad then self.padFor else self.keyFor)
    local list = {}
    -- (the keyboard's arrow keys for all four ways: one symbol of them)
    local arrows = not pad and k.up == "up" and k.down == "down" and k.decrease == "left" and k.increase == "right"
    if pad and k.up then
        -- One D-pad (moving, and changing a row's value as well).
        table.insert(list, { keys = { k.up }, label = "MOVE" })
    elseif arrows then
        table.insert(list, { keys = { "kb_arrows" }, label = "MOVE" })
    elseif k.up and k.down then
        table.insert(list, { keys = { k.up, k.down }, label = "MOVE" })
    end
    if not pad and not arrows and k.decrease and k.increase then
        table.insert(list, { keys = { k.decrease, k.increase }, label = "CHANGE" })
    end
    if k.select then
        table.insert(list, { keys = { k.select }, label = "SELECT" })
    end
    if k.back then
        table.insert(list, { keys = { k.back }, label = "BACK" })
    end
    if k.toggle then
        table.insert(list, { keys = { k.toggle }, label = "CLOSE" })
    end
    return list
end

-- The key hints under the panel: all in one row along its bottom, from the panel's left edge, a gap between each;
-- smaller when they'd run past its right edge.
function Menu:drawHints(y: number): number
    local list = self:hintList()
    local gap = px(22)
    local total = 0
    local widths = {}
    for i, e in ipairs(list) do
        widths[i] = hint(0, 0, e.keys, e.label, 1, false)
        total += widths[i]
    end
    total += gap * math.max(#list - 1, 0)
    -- (as large as the music player's, up to 1.15 times, set to the window's right edge as its are and reaching
    -- past the window's left edge when the narrower window has no room for them)
    local f = math.min(1.15, (W + px(140)) / math.max(total, 1))
    local x = X + W - px(4) - total * f
    for i, e in ipairs(list) do
        hint(x, y, e.keys, e.label, f, true)
        x += widths[i] * f + gap * f
    end
    return HINT_H * f + px(8)
end

-- How far in the menu is: 0 off the window's right edge, 1 in place.
function Menu:slide(now: number): number
    if not self.isOpen then
        local t = math.clamp((now - (self.closedAt or now)) / SLIDE_OUT, 0, 1)
        return 1 - t * t
    end
    local t = math.clamp((now - (self.openedAt or 0)) / SLIDE_IN, 0, 1)
    return 1 - (1 - t) ^ 3
end

-- A description's one row: how wide each character draws (DIN Mittelschrift, measured against the game's own text,
-- a touch generous so a row measured to fit never runs past the strip's edge).
local function charWidth(c: string, size: number): number
    if c:match("[iljI.,:;'!|`%s]") then
        return size * 0.26
    elseif c:match("[mwMW@%%]") then
        return size * 0.72
    elseif c:match("[A-Z0-9&#]") then
        return size * 0.55
    end
    return size * 0.48
end

local function charsOf(s: string): { string }
    local ok, out = pcall(function()
        local list = {}
        for _, code in utf8.codes(s) do
            table.insert(list, utf8.char(code))
        end
        return list
    end)
    if ok then
        return out
    end
    local bytes = {}
    for i = 1, #s do
        bytes[i] = s:sub(i, i)
    end
    return bytes
end

-- seconds at the start, how fast it slides (menu units a second), seconds at the end
local MARQUEE_HOLD, MARQUEE_SPEED, MARQUEE_END = 3.0, 40, 3.0

-- Draws one row of `line` from x (at y), kept between lo and hi: a line too long for that slides smoothly left until
-- its end reaches `stop`, waits, then starts over (characters show only while wholly between lo and hi).
function Menu:drawMarquee(line: string, x: number, y: number, lo: number, hi: number, stop: number, color: number,
    size: number, now: number)
    local m = self.marq
    if not m or m.text ~= line or m.size ~= size then
        local chars = charsOf(line)
        local at = { 0 }
        for i, c in ipairs(chars) do
            at[i + 1] = at[i] + charWidth(c, size)
        end
        m = { text = line, size = size, since = now, chars = chars, at = at }
        self.marq = m
    end
    local n = #m.chars
    local total = m.at[n + 1]
    if x + total <= hi then
        draw.text(line, x, y, color, { size = size })
        return
    end
    local over = x + total - stop
    local t = (now - m.since) % (MARQUEE_HOLD + over / px(MARQUEE_SPEED) + MARQUEE_END)
    local ox = x - math.clamp((t - MARQUEE_HOLD) * px(MARQUEE_SPEED), 0, over)
    local first = 1
    while first <= n and ox + m.at[first] < lo do
        first += 1
    end
    local last = first - 1
    while last < n and ox + m.at[last + 2] <= hi do
        last += 1
    end
    if last >= first then
        draw.text(table.concat(m.chars, "", first, last), ox + m.at[first], y, color, { size = size })
    end
end

function Menu:render()
    if self.isOpen and Capture.lost() then
        self:close()
    end
    self:repeatHeld()
    local now = os.clock()
    local closing = not self.isOpen
    if closing then
        if self.closedAt == nil or now - self.closedAt >= SLIDE_OUT then
            if self.closedAt ~= nil then
                self.closedAt = nil
                self.stack = {}
            end
            return
        end
    elseif drawOnTop and now - (self.openedAt or 0) < SLIDE_IN then
        -- Sliding in over another overlay sliding out (needs the game build's drawOnTop).
        pcall(drawOnTop)
    end
    local frame = self:current()
    if not frame then
        return
    end
    layout()
    -- Centred top to bottom in the window, by how tall this page drew last frame (its description strip counted at
    -- its tallest, so the menu doesn't shift as the description changes).
    Y = math.floor(VIEW.top + math.max((VIEW.bottom - VIEW.top - (self.tall or px(FULL_H))) / 2, px(MARGIN / SCALE)))
    local shown = self:slide(now)
    local backdrop = if self.isOpen and self.handoff then 1 elseif not self.isOpen and self.handedOff then 0 else shown
    X += math.floor((1 - shown) * (VIEW.right - X) + 0.5)
    if not closing and frame.page.update then
        pcall(frame.page.update, self, now)
    end
    local items = frame.items
    if not closing then
        self:hover()
    end
    if frame.free then
        -- Scrolled by the mouse wheel: the view stays where it was put until a key moves the cursor.
        frame.scroll = math.clamp(frame.scroll, 0, math.max(#items - VISIBLE, 0))
    else
        if frame.cursor < frame.scroll + 1 then
            frame.scroll = frame.cursor - 1
        elseif frame.cursor > frame.scroll + VISIBLE then
            frame.scroll = frame.cursor - VISIBLE
        end
        -- Keep a section header in view above the first selectable row.
        if frame.scroll > 0 and items[frame.scroll] and items[frame.scroll].kind == "header"
            and frame.cursor - frame.scroll + 1 <= VISIBLE then
            frame.scroll -= 1
        end
    end
    self.hits = {}
    self.widgets = {}
    self.boxes = {}
    local rows = math.min(#items, VISIBLE)
    local panelH = rows * ROW_H + px(16)

    -- Backdrop, title, and (on a page under the main window) the trail back to it.
    draw.rect(VIEW.left, VIEW.top, VIEW.right - VIEW.left, VIEW.bottom - VIEW.top, tocolor(0, 0, 0, math.floor(0x66 * backdrop)))
    draw.text(string.upper(frame.page.title or frame.page.id), X, Y, C.title, { size = TITLE_SIZE })
    local sub = resolve(frame.page.subtitle)
    if #self.stack > 1 then
        local trail = {}
        for i = 1, #self.stack - 1 do
            table.insert(trail, string.upper(self.stack[i].page.title or self.stack[i].page.id))
        end
        sub = table.concat(trail, "  /  ") .. (if sub then "   " .. sub else "")
    end
    local panelY = Y + px(48)
    if sub then
        draw.text(Format.clip(sub, fits(W, SUB_SIZE)), X + px(2), Y + px(42), C.teal, { size = SUB_SIZE })
        panelY = Y + px(70)
    end

    -- Panel.
    self.panel = { x = X, y = panelY, w = W, h = panelH }
    draw.rect(X, panelY, W, panelH, C.panel)
    draw.rect(X, panelY, W, px(2), C.teal)
    border(X, panelY, W, panelH)
    local y = panelY + px(8)
    for i = frame.scroll + 1, math.min(#items, frame.scroll + VISIBLE) do
        local item = items[i]
        local isSel = i == frame.cursor
        if selectable(item) then
            table.insert(self.hits, { x = X, y = y, w = W, h = ROW_H, row = i })
        end
        if item.kind == "header" then
            draw.text(string.upper(textOf(item)), X + px(20), y + px(12), C.teal, { size = HEAD_SIZE })
            draw.rect(X + px(20), y + ROW_H - px(3), W - px(40), 1, C.tealLine)
        else
            if isSel and item.kind ~= "button" then -- (a button row lights only its button)
                glow(X + px(6), y + px(2), W - px(12), ROW_H - px(4))
            end
            local color = if item.kind == "label" then C.dim else C.white
            local value, vcolor = self:rowValue(item, isSel)
            local valueW = 0
            if item.kind == "toggle" then
                local ok, on = pcall(item.get)
                valueW = Switch.draw(frame.page.id .. ":" .. textOf(item), X + W - px(24), y + ROW_H / 2,
                    ROW_H * 0.56, ok and on == true, C.switch)
                if isSel then
                    switchPulse(X + W - px(24), y + ROW_H / 2, ROW_H * 0.56, valueW)
                end
            elseif item.kind == "choice" then
                valueW = self:drawChoice(item, i, y, isSel)
            elseif item.kind == "number" and item.box then
                valueW = self:drawNumberBox(item, i, y, isSel)
            elseif item.kind == "button" then
                valueW = self:drawButton(item, y, isSel)
            elseif value then
                local v = Format.clip(value, fits(W * 0.45, ROW_SIZE))
                valueW = textWidth(v, ROW_SIZE)
                draw.text(v, X + W - px(24), y + px(6), vcolor, { size = ROW_SIZE, align = "right" })
            end
            local nameRoom = W - px(48) - (if valueW > 0 then valueW + px(12) else 0)
            draw.text(Format.clip(textOf(item), fits(nameRoom, ROW_SIZE)), X + px(24), y + px(6), color,
                { size = ROW_SIZE })
        end
        y += ROW_H
    end
    -- Scroll bar.
    if #items > VISIBLE then
        local trackH = panelH - px(16)
        local barH = math.max(trackH * VISIBLE / #items, px(20))
        local barY = panelY + px(8) + (trackH - barH) * frame.scroll / (#items - VISIBLE)
        draw.rect(X + W - px(6), panelY + px(8), 2, trackH, C.tealLine)
        draw.rect(X + W - px(7), barY, px(4), barH, C.teal)
    end

    -- Description / status strip: one row (a long one slides along to show the rest).
    local sy = panelY + panelH + px(6)
    local s = self.status
    local line, lcolor
    if s and now < s.untilTime then
        line, lcolor = s.text, s.color
    else
        self.status = nil
        local item = self:selected()
        line = item and resolve(item.desc)
        if item and item.kind == "number" and self.typed == "" and line == nil then
            line = "Type an exact amount with the number keys, or hold " .. cap(self.keyFor.decrease or "left")
                .. " / " .. cap(self.keyFor.increase or "right")
        end
        lcolor = C.teal
    end
    local size = math.min(HINT_SIZE + 1, 128)
    local stripH = DESC_H
    draw.rect(X, sy, W, stripH, C.strip)
    border(X, sy, W, stripH)
    if line then
        self:drawMarquee(line, X + px(20), sy + px(8), X + px(5), X + W - px(5), X + W - px(20), lcolor, size, now)
    end

    -- Key hints.
    local hintsH = self:drawHints(sy + stripH + px(14))
    self.tall = sy + DESC_H + px(14) + hintsH - Y
    -- An open drop-down, over everything.
    if self.dropdown then
        self:drawDropdown()
    end
    if closing then
        self.hits, self.panel, self.widgets = {}, nil, {}
    end
end

-- Picks row `i` of the shown page (a click on one of its parts).
function Menu:pickRow(i: number)
    local frame = self:current()
    if frame and frame.cursor ~= i then
        frame.cursor = i
        self:resetEntry()
    end
end

-- A choice row's value: a box with the picked option and a down arrow, at the row's right. Returns its width.
function Menu:drawChoice(item, i: number, y: number, isSel: boolean): number
    local options = optionsOf(item)
    local aw = px(18)
    -- As wide as the longest option and one character more, with the arrow beside it (at most most of the row).
    local longest = 0
    for _, o in ipairs(options) do
        longest = math.max(longest, textWidth(o, ROW_SIZE))
    end
    local bw = math.min(math.floor(longest + textWidth("x", ROW_SIZE) + px(12) + aw + px(20)), math.floor(W * 0.6))
    local bh = ROW_H - px(8)
    local bx, by = X + W - px(24) - bw, y + px(4)
    local open = self.dropdown ~= nil and self.dropdown.item == item
    draw.rect(bx, by, bw, bh, if open or isSel then C.tealGlow else C.strip)
    outline(bx, by, bw, bh, if open then C.pale elseif isSel then C.teal else C.tealLine)
    local text = options[choiceAt(item)] or ""
    draw.text(Format.clip(text, fits(bw - aw - px(30), ROW_SIZE)), bx + px(12), y + px(6), C.white, { size = ROW_SIZE })
    arrow(bx + bw - px(10) - aw / 2, by + bh / 2, aw, open, if isSel or open then C.white else C.pale)
    self.boxes[item] = { x = bx, y = by, w = bw, h = bh }
    return bw
end

-- An input box's width: its widest value (the row's `max`, at least two digits) with as much room right of it as
-- left, and an arrow's column either side.
local function boxParts(item: any?): (number, number, number)
    local aw = px(24) -- (each arrow's column)
    local widest = "00"
    if item and type(item.max) == "number" then
        local digits = string.rep("0", #tostring(math.floor(math.abs(item.max))))
        if #digits > #widest then
            widest = digits
        end
    end
    local numW = math.floor(textWidth(widest, ROW_SIZE) + px(12) * 2)
    return numW + aw * 2, numW, aw
end

-- A number row's input box (`box = true`): the value (the draft, or the digits being typed) between a left arrow
-- (lower) and a right arrow (higher); clicked, the arrows step it. Returns its width.
function Menu:drawNumberBox(item, i: number, y: number, isSel: boolean): number
    local bw, numW, aw = boxParts(item)
    local bh = ROW_H - px(8)
    local bx, by = X + W - px(24) - bw, y + px(4)
    draw.rect(bx, by, bw, bh, if isSel then C.tealGlow else C.strip)
    outline(bx, by, bw, bh, if isSel then C.teal else C.tealLine)
    draw.rect(bx + aw, by, 1, bh, C.tealLine)
    draw.rect(bx + aw + numW, by, 1, bh, C.tealLine)
    local now = current(item)
    local draft = self:draftOf(item)
    local text, color
    if isSel and self.typed ~= "" then
        text, color = self.typed, C.draft
    elseif draft ~= nil and draft ~= now then
        text, color = tostring(draft), C.draft
    else
        text, color = if now ~= nil then tostring(now) else "-", C.white
    end
    draw.text(text, bx + aw + numW / 2, y + px(6), color, { size = ROW_SIZE, align = "center" })
    local tint = if isSel then C.white else C.pale
    sideArrow(bx + aw / 2, by + bh / 2, px(16), true, tint)
    sideArrow(bx + bw - aw / 2, by + bh / 2, px(16), false, tint)
    for _, side in ipairs({ { -1, bx }, { 1, bx + aw + numW } }) do
        local dir, ax = side[1], side[2]
        table.insert(self.widgets, { x = ax, y = by, w = aw, h = bh, run = function(m)
            m:pickRow(i)
            m:nudge(dir)
        end })
    end
    return bw
end

-- A button row: a button as wide as an input box at the row's right, lit while it's picked.
function Menu:drawButton(item, y: number, isSel: boolean): number
    local bw = boxParts()
    local bh = ROW_H - px(8)
    local bx, by = X + W - px(24) - bw, y + px(4)
    draw.rect(bx, by, bw, bh, if isSel then C.pale else C.strip)
    if isSel then
        glow(bx, by, bw, bh)
    end
    outline(bx, by, bw, bh, if isSel then C.white else C.teal)
    local label = resolve(item.label) or "OK"
    draw.text(label, bx + bw / 2, y + px(6), if isSel then C.ink else C.pale, { size = ROW_SIZE, align = "center" })
    return bw
end

-- The open drop-down: its options in a list under the row's box (over it if there's no room below), the one the
-- keys or the cursor are on lit.
local DROP_ROWS = 8
function Menu:drawDropdown()
    local dd = self.dropdown
    local b = self.boxes[dd.item]
    if not b then
        self.dropdown = nil
        return
    end
    local options = optionsOf(dd.item)
    local shown = math.min(#options, DROP_ROWS)
    local rowH = ROW_H - px(4)
    local pad = px(4)
    local h = shown * rowH + pad * 2
    local y = b.y + b.h - 1
    if y + h > VIEW.bottom - px(8) then
        y = b.y - h + 1
    end
    -- Keep the lit option in view.
    if dd.at < dd.scroll + 1 then
        dd.scroll = dd.at - 1
    elseif dd.at > dd.scroll + shown then
        dd.scroll = dd.at - shown
    end
    dd.scroll = math.clamp(dd.scroll, 0, math.max(#options - shown, 0))
    draw.rect(b.x, y, b.w, h, C.ink)
    draw.rect(b.x, y, b.w, h, C.panel)
    border(b.x, y, b.w, h)
    local picked = choiceAt(dd.item)
    for k = 1, shown do
        local i = dd.scroll + k
        local oy = y + pad + (k - 1) * rowH
        if i == dd.at then
            glow(b.x + px(3), oy, b.w - px(6), rowH)
        end
        draw.text(Format.clip(options[i], fits(b.w - px(30), ROW_SIZE)), b.x + px(12), oy + (rowH - ROW_SIZE) / 2,
            if i == picked then C.teal elseif i == dd.at then C.white else C.pale, { size = ROW_SIZE })
    end
    if #options > shown then
        local trackH = h - pad * 2
        local barH = math.max(trackH * shown / #options, px(14))
        local barY = y + pad + (trackH - barH) * dd.scroll / (#options - shown)
        draw.rect(b.x + b.w - px(5), barY, px(3), barH, C.teal)
    end
    dd.box = { x = b.x, y = y, w = b.w, h = h, rowH = rowH, pad = pad, shown = shown }
end

-- The main menu's shortcut hint: the key that opens this menu and its name, in a row with other mods' hints, after
-- those with a lower `order` (the cheat menu 0, the music player 1) that are drawing theirs. Only on the main menu
-- (needs the game build's isMainMenu), faded while another mod's menu is open. The key is the gamepad's after a gamepad press, the
-- keyboard's after a key, a click or a mouse move.
function Menu:drawShortcut(order: number, label: string)
    if isMainMenu == nil then
        self.lastCursor = nil
        return
    end
    local ok, shown = pcall(isMainMenu)
    if not ok or not shown then
        self.lastCursor = nil
        return
    end
    local cok, c = pcall(function()
        return if getCursor then getCursor() else nil
    end)
    if cok and c then
        local last = self.lastCursor
        if last and (last.x ~= c.x or last.y ~= c.y) then
            self.usingPad = false
        end
        self.lastCursor = { x = c.x, y = c.y }
    end
    local key = if self.usingPad and self.padFor.toggle then self.padFor.toggle else self.keyFor.toggle
    if key == nil then
        return
    end
    -- (the hints are each as wide as they need, so each tells the others its width: at scale 1, as `wide`)
    local now, slot, after = os.clock(), 0, 0
    local before, beyond = {}, {}
    for who, other in pairs(self.shortcuts) do
        if now - other.at > 0.3 then
            self.shortcuts[who] = nil
        elseif other.order < order or (other.order == order and who < OWNER) then
            slot += 1
            table.insert(before, other)
        else
            after += 1
            table.insert(beyond, other)
        end
    end
    layout()
    -- Sized from the window's height alone (not this menu's own scale), so all the mods' hints come out the same size.
    local k = 0.7 * (VIEW.bottom - VIEW.top) / 720
    -- (always in the window's bottom right corner, the main screen too, as on the other menu screens: not under the
    -- hub's menu panel)
    local box = nil
    local c = cap(key)
    -- (an F key, or a button, as its picture, when it has one)
    local icon = if buttonIconsOk and (BUTTON_ICONS[key] or key:find("+", 1, true)) then true else nil
    local function sp(v: number): number
        return math.floor(v * k + 0.5)
    end
    local size, capH, kw, pad, gap, rowH, w, gapX
    local function measure()
        size = math.clamp(sp(15), 6, 128)
        capH = sp(22)
        kw = (if icon then iconCap(key, 0, 0, capH, false) else nil) or math.max(textWidth(c, size) + sp(10), sp(40))
        pad, gap = sp(8), sp(8)
        rowH = capH + pad * 2
        w = math.floor(pad + kw + gap + capsWidth(label, size) + pad)
        gapX = sp(8)
    end
    measure()
    local wide = w / k
    pcall(triggerEvent, SHORTCUT_SHOWN, root, OWNER, order, wide)
    -- The others' widths at this scale (one that doesn't say, an older version's: as wide as this one).
    local function widths(list): number
        local sum = 0
        for _, other in ipairs(list) do
            sum += math.floor((other.wide or wide) * k + 0.5)
        end
        return sum
    end
    -- All the mods' hints fit under the hub's menu panel: smaller when they'd run past it.
    local count = slot + after + 1
    local function rowW(): number
        return widths(before) + w + widths(beyond) + (count - 1) * gapX
    end
    if box and box.width > 0 then
        if rowW() > box.width then
            k *= box.width / rowW()
            measure()
            while rowW() > box.width and k > 0.05 do
                k *= 0.97
                measure()
            end
        end
    end
    -- In a row: under the hub's menu panel from its left edge (needs the game build's getMainMenu), else in the
    -- window's bottom right corner.
    local x, y
    if box then
        x = math.floor(box.x + widths(before) + slot * gapX)
        y = math.floor(box.y + box.height + sp(14))
    else
        local margin = math.floor(MARGIN * (VIEW.bottom - VIEW.top) / 720 + 0.5)
        x = math.floor(VIEW.right - margin - w - widths(beyond) - after * gapX)
        y = math.floor(VIEW.bottom - margin - rowH)
    end
    -- Another mod's menu open: this hint faded, so the open one's stands out. Drawn over that menu's backdrop once it
    -- has slid in (needs the game build's drawOnTop), so both hints keep their brightness.
    local other = self.overlay ~= nil and self.overlay ~= OWNER
    local a = if other then 0.35 else 1
    if other and drawOnTop and os.clock() - (self.overlayAt or 0) >= SLIDE_IN then
        pcall(drawOnTop)
    end
    local function fade(r: number, g: number, b: number, alpha: number): number
        return tocolor(r, g, b, math.floor(alpha * a + 0.5))
    end
    draw.rect(x, y, w, rowH, fade(0x06, 0x17, 0x22, 0xC8))
    -- (a thin light-blue border round it, as the main menu's tiles and the music player's hint)
    local t = math.max(math.floor(k + 0.5), 1)
    local line = fade(0x9C, 0xE4, 0xF2, 0xB4)
    draw.rect(x, y, w, t, line)
    draw.rect(x, y + rowH - t, w, t, line)
    draw.rect(x, y + t, t, rowH - t * 2, line)
    draw.rect(x + w - t, y + t, t, rowH - t * 2, line)
    local drawnIcon = false
    if icon then
        drawnIcon = iconCap(key, x + pad, y + pad, capH, true, fade(255, 255, 255, 255)) ~= nil
    end
    if not drawnIcon then
        draw.rect(x + pad, y + pad, kw, capH, fade(0xC3, 0xFD, 0xF9, 255))
        draw.text(c, x + pad + kw / 2, y + pad + sp(2), fade(0x06, 0x17, 0x22, 255), { size = size, align = "center" })
    end
    draw.text(label, x + pad + kw + gap, y + pad + sp(2), fade(255, 255, 255, 255), { size = size })
end

Menu.OWNER = OWNER
return Menu
