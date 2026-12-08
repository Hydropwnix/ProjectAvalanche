--[[
    Menu framework (shared with the Cheat Menu).

    A menu is a stack of pages. A page is a table:

        {
            id = "main",
            title = "CUSTOM MUSIC",                 -- big title (shown uppercase)
            subtitle = "Profile editor",        -- (optional) teal line under the title
            entry = "Something else",           -- (optional) its row on the main page's MORE list
            build = function(menu) -> {Item},   -- the rows; called when the page opens and on menu:refresh()
            update = function(menu, now),       -- (optional) called every frame while the page is shown
            card = { height = 150, draw = function(ctx) },  -- (optional) a panel above the rows, drawn by the page:
                                                --   ctx = { x, y, w, h, px, size, colors, menu, selected, cap }
        }

    A row with `inCard = true` is selectable but not drawn in the list: the card shows it (a card's own controls).

    Rows ("items") have a `kind`; every row may also have `desc`, a line shown in the strip under the panel
    while the row is selected:

        { kind = "header", text = "CREDITS" }                       -- section label, not selectable
        { kind = "label",  text = "..." }                           -- plain text, not selectable
        { kind = "action", text = "...", value = "...", run = function(menu) end }
        { kind = "page",   text = "...", page = "some-page-id" }
        { kind = "toggle", text = "...", get = function() -> boolean, set = function(value) end }
        { kind = "buttons", text = "...", buttons = { { label = "PLAY", run = function(menu) end }, ... } }
                                                                    -- left / right pick a button, select presses it
        { kind = "number", text = "...", get = function() -> number?, min = 0, max = 100,
          apply = function(value) -> (boolean, string?) }

    `text` (and `value`, `desc`) may be functions returning a string, for rows whose text changes.
    A page may set `width` (in the menu's units, 620 by default) for a narrower or wider panel; its side list
    `side.width` (600 by default), `side.rowH` (taller rows), `side.left = true` (the list left of the page, not
    right), `side.height` (the least height of the list and the page beside it), and `side.toLabel` /
    `side.backLabel` (the left / right key's hint into the list and back out), `side.tabDesc` (a drawer's tab's line).
    A page may have several drawers (`drawers = { side, side, ... }`, each with `drawer = true`, a `title` and an
    `icon`: "list" or "apps"): their tabs stand one under the other on the page's left edge. Left from the page goes
    onto the tabs (the one shown last lit), up / down pick between them, and only Enter (or a click) opens one; the
    keys then go into its list. Left from a drawer's list goes back onto the tabs.
    Any row may have `mark = "check"` (an icon at its right end, in place of its value; `markColor`).
    Any row may have `thumb` (a texture id: a small 16:9 picture left of its name; false: an empty frame).
    A slider row: { kind = "slider", text, min, max, step, get, set, format? } changes at once with left / right and
    draws a bar; `format(value)` gives the text at its right.
    Any row may have `on = { [action] = function(menu, item) }` for keys of its own (an action in settings.keys other
    than the menu's), and `onLabel = { [action] = "LABEL" }` to show them in the hints while the row is selected.

    Number rows keep a draft: increase / decrease (or typing digits) change the draft, select applies it through
    `apply`, back throws the draft away. Nothing changes in the game until select is pressed. Holding increase /
    decrease speeds up: the row's `step` (default 1,000) times 10 every HOLD_SPEEDUP seconds, up to `maxStep`.

    A side list may have tabs (`side.tabs = function(menu) -> { names }`): a strip of them over its search box,
    `prev_tab` / `next_tab` (or a click) switch them, and `side.build(menu, query, tab)` builds the one shown. The
    first tab is the one shown each time the drawer comes out.

    Any row may have `icon = "heart"` (a texture of this package, drawn tinted left of its name; `iconColor`).
    A row's `on.context` also runs on a right click on it (and its key, `context`).

    A side list may have small buttons over it (`side.controls(menu, tab) -> { { icon, run, desc, place, on } }`,
    left to right): `place = "tab"` sits in the shown tab's chip (a red X), anything else at the strip's right end
    (a pencil). They're the list's row -1, up from its search box; left / right pick between them.

    menu:confirm(title, text, yes, done, note?) asks yes or no (CANCEL picked first); done(menu) on yes.
    menu:grab({ move = function(menu, dir), drop = function(menu) }): up / down go to `move` (a row being moved),
    Enter, Backspace or a click to `drop`.

    menu:dropdown(options, anchor, title?) opens a small list over the menu under `anchor` ({ x, y, w, h }, or the
    selected row's with nil): options = { { text, run = function(menu), desc?, more? } } (`more`: it opens another
    list; left goes back to this one). menu:ask(title, default, done) asks for a name (typed; Enter with nothing
    typed takes `default`): done(menu, text).

    While the menu is open it holds the arrows, Enter and Backspace (captureMenuKeys), so the game underneath
    doesn't react to them.
]]

local Format = require("lib/format")
local Switch = require("lib/switch")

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

-- (v3.1: on Project Avalanche v0.4.3, the old game build's calls made of the level-2 ones: lib/compat.luau)
local Compat = require("lib/compat")
local getScreen, isMainMenu, playMenuSound = Compat.getScreen, Compat.isMainMenu, Compat.playMenuSound
local getMainMenu: any, drawOnTop: any = nil, nil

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
-- The key hints' largest size, of the hint size (their pictures and labels; smaller when they'd not fit).
local HINT_MOST = 1.15
-- (17: the main page's settings all fit under the player card without scrolling)
local VISIBLE = 17
-- The part of the stage the window shows (stage units).
local VIEW = { left = 0, top = 0, right = 1280, bottom = 720 }

-- The full-size layout's width and its tallest (a full panel, a subtitle and the strips under it). A page with a
-- side list (`side`) is wider: its own column, then SIDE_GAP, then the list's SIDE_W.
local FULL_W, FULL_H = 620, 70 + VISIBLE * 34 + 16 + 6 + 34 + 14 + 22
local SIDE_W, SIDE_GAP = 600, 16
local SX, SW = 0, 0 -- the side list's x and width (0 wide without one)
-- A drawer side list (`side.drawer`) sits to the page's left, tucked behind it until its tab (TAB_W x TAB_H, sticking
-- out of the page's left edge at its top) pulls it out; SX is then where it sits when fully out.
local TAB_W, TAB_H = 40, 46
-- A drawer opening or closing, and a fold (a `kind = "fold"` row: the rows after it under a bar that opens and closes)
-- take DRAWER_TIME seconds, slowing as they arrive.
local DRAWER_TIME = 0.28
local BAR_H = 36 -- a fold's bar

-- Holding up / down keeps moving: after HOLD_DELAY, a row each HOLD_EVERY (HOLD_FAST once held HOLD_SPEEDUP_AFTER).
-- It stops at the key's release, when the menu closes, and after HOLD_LIMIT at most (a lost release can't keep it
-- going for long).
local HOLD_DELAY, HOLD_EVERY, HOLD_FAST, HOLD_SPEEDUP_AFTER, HOLD_LIMIT = 0.35, 0.075, 0.03, 1.5, 20
-- Left / right held on a slider: a step each HOLD_SLIDE. A slider's bar dragged with the mouse: followed at most
-- every DRAG_EVERY.
local HOLD_SLIDE, DRAG_EVERY = 0.1, 0.08

-- Works out the layout for the window as it is now (it can be resized, or switched to another display mode).
local function layout(split: boolean?, drawer: boolean?, pageW: number?, sideW: number?, sideLeft: boolean?)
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
    local mainW = pageW or FULL_W
    local listW = sideW or SIDE_W
    local fullW = if drawer then mainW + listW + TAB_W elseif split then mainW + SIDE_GAP + listW else mainW
    k = math.min(k, (w - MARGIN * 2) / (fullW * SCALE), (h - MARGIN * 2) / (FULL_H * SCALE))
    scale = SCALE * math.max(k, 0.2)
    W = px(mainW)
    SW = if split then px(listW) else 0
    local right = math.floor(view.right - px(MARGIN / SCALE))
    if drawer then
        -- The page against the window's right edge, its drawer (when out) to its left.
        X = right - W
        SX = X - SW
    else
        X = if split and not sideLeft then right - SW - px(SIDE_GAP) - W else right - W
        SX = if sideLeft then X - px(SIDE_GAP) - SW else right - SW
    end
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
        pink = tocolor(0xFF, 0x6F, 0xA8),
        popup = tocolor(0x0A, 0x22, 0x31, 0xF5),
        -- A window's thin border, and the glow's rings around a highlighted option (inner to outer).
        border = tocolor(0x9C, 0xE4, 0xF2, 0xB4),
        glowSoft = tocolor(0x8F, 0xE8, 0xF5, 0xA0),
        glow = { tocolor(0x8F, 0xE8, 0xF5, 0x70), tocolor(0x8F, 0xE8, 0xF5, 0x38), tocolor(0x8F, 0xE8, 0xF5, 0x18) },
    }
    C.switch = {
        -- (on: a bright green (lighter than the equipment menus' lit edge), glowing, its knob black)
        on = tocolor(0x74, 0xE6, 0xB4),
        offFill = tocolor(0x06, 0x17, 0x22, 0xE0),
        offLine = tocolor(0xC3, 0xFD, 0xF9, 0x70),
        knobOn = tocolor(0x0D, 0x14, 0x1A),
        knobOff = tocolor(0xC3, 0xFD, 0xF9, 0x90),
    }
    -- (a row that can't be used now: its switch faded, no glow)
    C.switchDim = {
        on = tocolor(0x74, 0xE6, 0xB4, 0x48),
        offFill = tocolor(0x06, 0x17, 0x22, 0x90),
        offLine = tocolor(0xC3, 0xFD, 0xF9, 0x30),
        knobOn = tocolor(0x0D, 0x14, 0x1A, 0xC0),
        knobOff = tocolor(0xC3, 0xFD, 0xF9, 0x38),
        noGlow = true,
    }
end

-- A box's outline, 1 unit wide.
local function outline(x: number, y: number, w: number, h: number, color: number)
    draw.rect(x, y, w, 1, color)
    draw.rect(x, y + h - 1, w, 1, color)
    draw.rect(x, y + 1, 1, math.max(h - 2, 0), color)
    draw.rect(x + w - 1, y + 1, 1, math.max(h - 2, 0), color)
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

-- A row's icon (`item.icon`): this package's texture of that name, `s` square at x, y, tinted; a heart drawn in
-- squares when the texture can't be drawn.
local HEART = { "0110110", "1111111", "1111111", "0111110", "0011100", "0001000" }
local iconsOk = true
local function rowIcon(name: string, x: number, y: number, s: number, color: number)
    if iconsOk then
        local ok, drawn = pcall(draw.image, x, y, s, s, getResourceName() .. ":texture/" .. name, color)
        if ok and drawn ~= false then
            return
        end
        iconsOk = false
    end
    if name == "heart" or name == "heart_line" then
        local c = s / 7
        for r, line in ipairs(HEART) do
            for k = 1, 7 do
                if line:sub(k, k) == "1" then
                    draw.rect(math.floor(x + (k - 1) * c), math.floor(y + s * 0.1 + (r - 1) * c),
                        math.ceil(c), math.ceil(c), color)
                end
            end
        end
    elseif name == "x" then
        local n = 7
        for k = 0, n - 1 do
            local c = s / n
            draw.rect(x + k * c, y + k * c, c, c, color)
            draw.rect(x + (n - 1 - k) * c, y + k * c, c, c, color)
        end
    elseif name == "check" then
        -- (a tick: down to the bottom, then up to the right)
        local c = s / 9
        for k = 0, 2 do
            draw.rect(x + (1 + k) * c, y + (4 + k) * c, c * 1.4, c * 1.4, color)
        end
        for k = 0, 4 do
            draw.rect(x + (4 + k) * c, y + (5 - k) * c, c * 1.4, c * 1.4, color)
        end
    else
        draw.rect(x + s * 0.2, y + s * 0.2, s * 0.6, s * 0.6, color)
    end
end

-- The menu does no key repeat of its own: one key press is one step, so a key release that never arrives can't
-- keep it moving. (Holding a key still repeats if the game passes on the OS's auto-repeat.)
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

-- A row that can't be used now (`dim`: true or a function giving it): drawn faded, and passed over by the cursor
-- and the pointer; were it reached anyway, picking or changing it says why (`dimWhy`). A buttons row's button may be
-- dimmed the same way (`dim` on the button): left / right pass over it.
local function dimmed(item): boolean
    local d = item.dim
    if type(d) == "function" then
        local ok, v = pcall(d)
        return ok and v == true
    end
    return d == true
end

local function selectable(item): boolean
    return item.kind ~= "label" and item.kind ~= "header" and not dimmed(item)
end

-- The next button of a buttons row from `at` going `dir` that isn't dimmed, or nil past its end.
local function nextButton(item, at: number, dir: number): number?
    local i = at + dir
    while i >= 1 and i <= #item.buttons do
        if not dimmed(item.buttons[i]) then
            return i
        end
        i += dir
    end
    return nil
end

-- Off a row or button that became dimmed (a setting not used now): onto the nearest one that can be used.
local function offDimmed(menu, list)
    local items = list.items
    for _, it in ipairs(items) do
        if it.kind == "buttons" then
            local at = menu.buttonAt[it.text] or 1
            if it.buttons[at] and dimmed(it.buttons[at]) then
                local to = nextButton(it, at, -1) or nextButton(it, at, 1)
                if to then
                    menu.buttonAt[it.text] = to
                end
            end
        end
    end
    local c = list.cursor
    if type(c) == "number" and c >= 1 and items[c] and not selectable(items[c]) then
        for d = 1, #items do
            if items[c + d] and selectable(items[c + d]) then
                list.cursor = c + d
                return
            elseif items[c - d] and selectable(items[c - d]) then
                list.cursor = c - d
                return
            end
        end
    end
end

-- The key names the game uses, as shown on a key cap.
local KEY_CAPS = {
    insert = "INS", del = "DEL", pause = "PAUSE", scroll = "SCRL", num_add = "NUM+", num_sub = "NUM-", num_mul = "NUM*",
    num_div = "NUM/", num_dec = "NUM.", bksp = "BACKSPACE",
    dp_up = "D-PAD", dp_down = "D-PAD", dp_left = "D-PAD", dp_right = "D-PAD", pad_a = "A", pad_b = "B", pad_x = "X",
    pad_y = "Y", pad_lb = "LB", pad_rb = "RB", pad_view = "VIEW", pad_menu = "MENU", pad_ls = "L3", pad_rs = "R3",
}

-- A PlayStation controller's names for the buttons, shown while one is the controller last pressed (Sony's, or the
-- Xbox one Steam or DS4Windows make of it: the game's `isPlayStationController`, not there on older games).
local PS_CAPS = {
    pad_a = "CROSS", pad_b = "CIRCLE", pad_x = "SQUARE", pad_y = "TRIANGLE", pad_lb = "L1", pad_rb = "R1",
    pad_view = "SHARE", pad_menu = "OPTIONS",
}

local function playStation(): boolean
    if typeof(isPlayStationController) ~= "function" then
        return false
    end
    local ok, on = pcall(isPlayStationController)
    return ok and on == true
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

-- A highlighted row's name or value too wide for its part of the row scrolls through it (held at its start a moment,
-- then sliding left, a second copy following round), clipped to its part (draw.text's clipX / clipW: the Enhanced
-- Menus game update); otherwise, and on a game without clipped text, cut short with "...".
local MARQUEE_HOLD, MARQUEE_SPEED = 1.0, 40
local marqueeKey: string? = nil
local marqueeAt = 0
local clipText: boolean? = nil

local function rowText(key: string, text: string, x: number, y: number, room: number, color: number, size: number,
    align: string?, active: boolean, scale: number)
    local fits = #text <= math.max(math.floor(room / textWidth("x", size)), 4)
    if fits or not active or clipText == false then
        draw.text(Format.clip(text, math.max(math.floor(room / textWidth("x", size)), 4)), x, y, color,
            { size = size, align = align })
        return
    end
    local now = os.clock()
    if marqueeKey ~= key then
        marqueeKey, marqueeAt = key, now
    end
    local left = if align == "right" then x - room else x
    local wide = #text * size * 0.56
    local span = wide + size * 2
    local shift = (math.max(now - marqueeAt - MARQUEE_HOLD, 0) * MARQUEE_SPEED * scale) % span
    local opts = { size = size, clipX = left, clipW = room }
    local shown = Format.clip(text, 250)
    if not pcall(draw.text, shown, left - shift, y, color, opts) then
        clipText = false
        draw.text(Format.clip(text, math.max(math.floor(room / textWidth("x", size)), 4)), x, y, color,
            { size = size, align = align })
        return
    end
    clipText = true
    draw.text(shown, left - shift + span, y, color, opts)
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
    self.buttonAt = {} -- a buttons row's text -> its picked button
    self.typed = "" -- digits typed on the current number row
    self.status = nil -- { text, color, untilTime }
    self.holdStart = nil -- when increase / decrease went down (for the speed-up)
    self.hold = nil -- { action, key, since, nextAt }: up / down held down
    self.editing = nil -- the slider row being changed (Enter starts and ends it)
    self.hits = {} -- the shown frame's clickable areas (the mouse)
    self.sideMem = {} -- page id -> its side list (its tab, rows and cursor stay through the menu closing)
    self.popup = nil -- an open dropdown: { options, cursor, anchor, title, parent }
    self.prompt = nil -- an open name box: { title, text, default, done }
    self.keys = {} -- key name -> action
    self.keyFor = {} -- action -> its first keyboard key (shown in the hints)
    self.padFor = {} -- action -> its first gamepad key (shown in the hints after a gamepad press)
    self.usingPad = false
    self.overlay = nil -- the resource whose overlay is open (this one's or another's)
    self.lastCursor = nil -- the cursor at the last shortcut hint (a mouse move shows the keyboard's key)
    pcall(addEvent, OVERLAY_OPENED)
    pcall(addEventHandler, OVERLAY_OPENED, root, function(who)
        self.overlay = who
        self.overlayAt = os.clock()
        if who ~= getResourceName() and self.isOpen then
            -- (switched to another mod's menu: its backdrop takes over, so this one's isn't faded out under it)
            self.handedOff = true
            self:close()
        end
    end)
    self.shortcuts = {} -- other mods' shortcut hints: name -> { order, at, wide } (wide: its width at scale 1)
    pcall(addEvent, SHORTCUT_SHOWN)
    pcall(addEventHandler, SHORTCUT_SHOWN, root, function(who, order, wide)
        if who ~= getResourceName() and type(order) == "number" then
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

-- Drawers and folds -----------------------------------------------------------------------------------------------

-- How far out an opening / closing part is (0 shut, 1 out): `a` = { open, at, from }, nil for shut. Turned around
-- halfway, it carries on from where it was.
local function anim(a, now: number): number
    if a == nil then
        return 0
    end
    local t = math.clamp((now - a.at) / DRAWER_TIME, 0, 1)
    local e = 1 - (1 - t) ^ 3
    return a.from + ((if a.open then 1 else 0) - a.from) * e
end

-- The drawer and the fold stay as they were left while the game runs (the menu reopens with them so).
function Menu:drawerOut(): boolean
    return self.drawer ~= nil and self.drawer.open
end

function Menu:foldOpen(): boolean
    return self.fold ~= nil and self.fold.open
end

function Menu:setDrawer(open: boolean, toPage: boolean?)
    if open == self:drawerOut() then
        return
    end
    self.drawer = { open = open, at = os.clock(), from = anim(self.drawer, os.clock()) }
    local frame = self:current()
    if frame and not open and (frame.focus == "side" or frame.focus == "tab") then
        if frame.page.drawers and not toPage then
            -- (several drawers: the closed one's tab stays lit, the keys on it, until moved off)
            self:focus("tab")
            self.tabAt = self.drawerAt or 1
            self.lastTab = self.tabAt
        else
            self:focus("main")
        end
    end
end

function Menu:setFold(open: boolean)
    if open == self:foldOpen() then
        return
    end
    self.fold = { open = open, at = os.clock(), from = anim(self.fold, os.clock()) }
    -- Folded away with the cursor in it: the cursor goes to the fold's bar.
    local frame = self:current()
    if frame and not open and frame.foldAt and frame.cursor > frame.foldAt then
        frame.cursor = frame.foldAt
        self.editing = nil
    end
end

-- A row folded away (after a shut fold's bar): not drawn, the keys pass it by.
local function folded(menu, frame, i: number): boolean
    return frame.foldAt ~= nil and i > frame.foldAt and not menu:foldOpen()
end

local function isDrawer(frame): boolean
    return frame ~= nil and frame.page.side ~= nil and frame.page.side.drawer == true
end

-- Pages -----------------------------------------------------------------------------------------------------------

function Menu:register(page)
    assert(type(page.id) == "string", "a page needs an id")
    assert(type(page.build) == "function", "a page needs a build function")
    if type(page.drawers) == "table" and #page.drawers > 0 then
        for i, d in ipairs(page.drawers) do
            d.drawer = true
            d.memKey = ":" .. i
        end
        page.side = page.drawers[1]
    end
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
        print("custom-music: page " .. frame.page.id .. " failed to build: " .. tostring(items))
        items = { { kind = "label", text = "This page failed to build (see the game log)." } }
    end
    frame.items = items
    frame.cursor = firstSelectable(items, math.clamp(frame.cursor or 1, 1, math.max(#items, 1)), 1)
        or firstSelectable(items, #items, -1)
        or 1
    frame.foldAt = nil
    for i, it in ipairs(items) do
        if it.kind == "fold" then
            frame.foldAt = i
            break
        end
    end
    if folded(self, frame, frame.cursor) then
        frame.cursor = frame.foldAt
    end
    -- A side list: its own rows, cursor and scroll, beside the page (`side = { title, build }`).
    local side = frame.page.side
    if side then
        -- (the list as it was left, the last time this page was shown: its tab, and the row it was on)
        local list = frame.side or self.sideMem[frame.page.id .. (side.memKey or "")]
            or { cursor = 1, scroll = 0, query = "", tab = 1 }
        list.tabs = nil
        if side.tabs then
            local tok, names = pcall(side.tabs, self)
            list.tabs = if tok and type(names) == "table" and #names > 0 then names else { "List" }
            list.tab = math.clamp(list.tab or 1, 1, #list.tabs)
        end
        list.controls = nil
        if side.controls then
            local cok, cs = pcall(side.controls, self, list.tab or 1)
            if cok and type(cs) == "table" and #cs > 0 then
                list.controls = cs
                list.topAt = math.clamp(list.topAt or #cs, 1, #cs)
            end
        end
        local sok, sitems = pcall(side.build, self, list.query or "", list.tab or 1)
        if not sok then
            print("custom-music: page " .. frame.page.id .. "'s list failed to build: " .. tostring(sitems))
            sitems = { { kind = "label", text = "This list failed to build (see the game log)." } }
        end
        list.items = sitems
        if list.cursor == -1 and not list.controls then
            list.cursor = 0
        end
        if (list.cursor or 1) > 0 or not side.search then
            list.cursor = firstSelectable(sitems, math.clamp(list.cursor or 1, 1, math.max(#sitems, 1)), 1)
                or firstSelectable(sitems, #sitems, -1)
                or (if side.search then 0 else 1)
        end
        frame.side = list
        self.sideMem[frame.page.id .. (side.memKey or "")] = list
    else
        frame.side = nil
        frame.focus = nil
    end
    if frame.focus == "side" and (not frame.side
        or (not firstSelectable(frame.side.items, 1, 1) and not (side and side.search))) then
        frame.focus = nil
    end
end

-- The rows the keys move in: the page's own, or its side list's while that has the focus.
function Menu:pane()
    local frame = self:current()
    if frame and frame.focus == "side" and frame.side then
        return frame.side
    end
    return frame
end

-- Moves the focus between a page and its side list (`to` = "side" or "main").
function Menu:focus(to: string)
    local frame = self:current()
    if not frame or not frame.side then
        return
    end
    if to == "side" and not firstSelectable(frame.side.items, 1, 1) and not frame.page.side.search then
        return
    end
    if frame.focus == "side" and to ~= "side" then
        frame.side.memCursor = frame.side.cursor -- (the row it was on: back into the list, it's there again)
    end
    frame.focus = if to == "side" or to == "tab" then to else nil
    if to == "side" and isDrawer(frame) then
        self:setDrawer(true)
    end
    if to == "tab" then
        -- (onto the tabs: the last one used lit, or the first; lit only, nothing opens until Enter)
        self.tabAt = self.lastTab or self.drawerAt or 1
    end
    frame.side.typing = false
    self.editing = nil
    self:resetEntry()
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
    local frame = { page = page, items = {}, cursor = page.start or 1, scroll = 0 }
    -- (`buttonStart = { [a buttons row's text] = button }`: where its buttons rows start, each time it opens)
    for text, at in pairs(page.buttonStart or {}) do
        self.buttonAt[text] = at
    end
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

-- A page with several drawers (`drawers`): the list of drawer `i` is the one shown (its tab's).
function Menu:showDrawer(i: number)
    local frame = self:current()
    local drawers = frame and frame.page.drawers
    if not drawers or not drawers[i] then
        return
    end
    self.drawerAt = i
    self.lastTab = i
    if frame.page.side ~= drawers[i] then
        if frame.side then
            frame.side.memCursor = frame.side.cursor
        end
        frame.page.side = drawers[i]
        frame.side = nil
        self:build(frame)
    end
end

-- A drawer's tab picked (Enter or a click): its drawer comes out (another's goes) and the keys go into its list.
function Menu:openTab(i: number)
    local frame = self:current()
    if not frame then
        return
    end
    if frame.page.drawers then
        self:showDrawer(i)
    end
    self:intoList(frame)
end

-- The tabs, left of the page (the drawer's, onto which left from the page goes): lit only.
function Menu:toTabs()
    local frame = self:current()
    if frame and isDrawer(frame) then
        self:focus("tab")
    end
end

local function capture(on: boolean)
    if captureMenuKeys then
        captureMenuKeys(on)
    end
end

function Menu:open(first: string?)
    local now = os.clock()
    -- Reopened while still sliding out: carry on from where it is.
    local e = if self.closedAt then self:slide(now) else 0
    self.openedAt = now - (1 - (1 - e) ^ (1 / 3)) * SLIDE_IN
    self.closedAt = nil
    -- Switched to from another mod's open menu: the backdrop at its full darkness at once (that one's goes as this
    -- one's comes, so the screen stays as dark as with one menu open).
    self.handoff = self.overlay ~= nil and self.overlay ~= getResourceName()
    self.handedOff = false
    self.overlay = getResourceName()
    pcall(triggerEvent, OVERLAY_OPENED, root, getResourceName())
    -- Drawn over every other mod from now on, so it slides in on top of a menu sliding out (the Enhanced Menus game
    -- update's draw.toFront; each mod otherwise draws over the ones loaded before it).
    if (draw :: any).toFront then
        pcall((draw :: any).toFront)
    end
    self.isOpen = true
    capture(true)
    self.stack = {}
    self.drafts = {}
    self:push(first or "main")
end

function Menu:close()
    if self.isOpen then
        if self.overlay == getResourceName() then
            self.overlay = nil
        end
        pcall(triggerEvent, OVERLAY_CLOSED, root, getResourceName())
        -- (the pages stay until it has slid out: render clears them)
        self.closedAt = os.clock()
    end
    self.isOpen = false
    self.lastMouse = nil
    local top = self:current()
    if top and top.focus == "side" and top.side then
        top.side.memCursor = top.side.cursor
    end
    capture(false)
    if self.closedAt == nil then
        self.stack = {}
    end
    self.drafts = {}
    self.holdStart = nil
    self.hold = nil
    self.editing = nil
    self.popup = nil
    self.prompt = nil
    if self.grabbing then
        self:drop()
    end
    self:resetEntry()
end

function Menu:toggle()
    if self.isOpen then
        self:close()
    else
        self:open()
    end
end

-- The key for `action` as its cap shows ("\\", "Y"...): the gamepad's after a gamepad press.
function Menu:keyName(action: string): string
    local k = (if self.usingPad then self.padFor[action] else nil) or self.keyFor[action] or self.padFor[action]
    return if k then cap(k) else action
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

-- Tabs, dropdowns and the name box ---------------------------------------------------------------------------------

-- Shows tab `i` of the shown page's side list (going round past either end), into its first row.
function Menu:setTab(i: number)
    local frame = self:current()
    local list = frame and frame.side
    if not list or not list.tabs then
        return
    end
    local n = #list.tabs
    i = ((i - 1) % n) + 1
    if frame.focus ~= "side" then
        self:focus("side")
    end
    if list.tab == i then
        return
    end
    -- On the buttons over the list (the pencil, a playlist's X), switching tabs stays on them: on the one picked last
    -- (by its icon) when the new tab has it, else the last of them (the pencil).
    local wasTop = list.cursor == -1 and list.controls ~= nil
    -- Each tab (by its name) keeps the row it was on and its scroll, for coming back to it.
    list.tabMem = list.tabMem or {}
    local oldName = list.tabs[list.tab or 1]
    if oldName and (list.cursor or 0) > 0 then
        list.tabMem[oldName] = { cursor = list.cursor, scroll = list.scroll }
    end
    list.tab = i
    list.scroll, list.free, list.typing = 0, false, false
    list.cursor = if wasTop then -1 else 1
    self:build(frame)
    if wasTop and list.controls then
        list.topAt = #list.controls
        for k, c in ipairs(list.controls) do
            if c.icon == list.topIcon then
                list.topAt = k
            end
        end
        return
    end
    local mem = list.tabMem[list.tabs[i] or ""]
    if mem and list.items[mem.cursor] and selectable(list.items[mem.cursor]) then
        list.cursor, list.scroll = mem.cursor, mem.scroll or 0
        return
    end
    if list.cursor ~= -1 and not firstSelectable(list.items, 1, 1) and frame.page.side.search then
        list.cursor = 0
    end
end

function Menu:stepTab(dir: number)
    local frame = self:current()
    local list = frame and frame.side
    if not list or not list.tabs or not (not isDrawer(frame) or self:drawerOut()) then
        return
    end
    self:setTab((list.tab or 1) + dir)
end

-- Where the selected row was drawn last frame (a dropdown opens under it).
function Menu:anchor()
    local frame = self:pane()
    local r = frame and frame.rects and frame.rects[frame.cursor]
    return r
end

-- Opens a dropdown of `options` under `anchor` (the selected row's place with nil). From an open one, it replaces it
-- (left goes back to it).
function Menu:dropdown(options, anchor, title: string?)
    if #options == 0 then
        return
    end
    local parent = self.popup
    local at = anchor or (parent and parent.rects and parent.rects[parent.cursor]) or self:anchor()
    self.popup = { options = options, cursor = 1, anchor = at, title = title, parent = parent }
    self.hold = nil
end

function Menu:closePopup()
    self.popup = nil
end

-- Runs the dropdown's picked option (the dropdown closes first: the option may open another).
function Menu:popupPick()
    local p = self.popup
    local o = p and p.options[p.cursor]
    if not o then
        return
    end
    if not o.more then
        self.popup = nil
    end
    local ok, err = pcall(o.run, self)
    if not ok then
        self.popup = nil
        self:warn("Failed: " .. tostring(err))
    end
end

-- Asks for a name: a box over the menu that takes typing; Enter with nothing typed takes `default`.
function Menu:ask(title: string, default: string, done)
    self.popup = nil
    self.hold = nil
    self.prompt = { kind = "name", title = title, text = "", default = default, done = done }
end

-- Asks yes or no in a box over the menu: `yes` names the yes button (DELETE...), CANCEL is picked first.
function Menu:confirm(title: string, text: string, yes: string, done, note: string?)
    self.popup = nil
    self.hold = nil
    self.prompt = { kind = "confirm", title = title, text = text, yes = yes, done = done, note = note, pick = 2 }
end

-- A row being moved: up / down go to `move`, Enter / Backspace / a click put it down (`drop`).
function Menu:grab(handlers)
    self.popup = nil
    self.hold = nil
    self.grabbing = handlers
end

function Menu:drop()
    local g = self.grabbing
    self.grabbing = nil
    if g and g.drop then
        local ok, err = pcall(g.drop, self)
        if not ok then
            self:warn(tostring(err))
        end
    end
end

local MAX_NAME = 24

-- Each word's first letter in capitals (the keys come in as lower case).
local function titleCase(s: string): string
    return (string.gsub(s, "(%w)(%w*)", function(a, b)
        return string.upper(a) .. b
    end))
end

function Menu:promptDone()
    local p = self.prompt
    if not p then
        return
    end
    if p.kind == "confirm" then
        self.prompt = nil
        local ok, err = pcall(p.done, self)
        if not ok then
            self:warn("Failed: " .. tostring(err))
        end
        return
    end
    local text = string.gsub(string.gsub(p.text, "^%s+", ""), "%s+$", "")
    if text == "" then
        text = p.default
    else
        text = titleCase(text)
    end
    self.prompt = nil
    local ok, err = pcall(p.done, self, text)
    if not ok then
        self:warn("Failed: " .. tostring(err))
    end
end

-- Input -----------------------------------------------------------------------------------------------------------

-- A side list with a search box (`side.search`) has it as its row 0, above the first row.
local SEARCH_ROW = { kind = "search", text = "Search" }

local function searchable(frame): boolean
    return frame ~= nil and frame.side ~= nil and frame.page.side.search ~= nil
end

-- A drawer's tab while it has the keys (it opens the list; left / down / Enter go into it, right back to the page).
local TAB_ROW = { kind = "tab", text = "Songs", desc = "Left, down or Enter: into the songs. Right: back to the player." }

function Menu:selected()
    local top = self:current()
    if top and top.focus == "tab" then
        -- (`side.tabDesc`: the tab's own line, for a list that isn't songs; with several drawers, the lit tab's)
        local spec = top.page.side
        if top.page.drawers then
            spec = top.page.drawers[self.tabAt or 1] or spec
            local d = resolve(spec.tabDesc) or ("Enter opens " .. (resolve(spec.title) or "it") .. ".")
            return { kind = "tab", text = resolve(spec.title) or TAB_ROW.text,
                desc = d .. " Up / down: the other tab. Right: back to the player." }
        end
        local d = spec and spec.tabDesc
        return if d then { kind = "tab", text = TAB_ROW.text, desc = d } else TAB_ROW
    end
    local frame = self:pane()
    if frame and frame.cursor == 0 then
        return SEARCH_ROW
    end
    if frame and frame.cursor == -1 and frame.controls then
        return frame.controls[frame.topAt or 1]
    end
    return frame and frame.items[frame.cursor]
end

function Menu:move(dir: number, held: boolean?)
    if self.prompt then
        return
    end
    local p = self.popup
    if p then
        local n = #p.options
        local i = p.cursor + dir
        if i < 1 or i > n then
            if held then
                return
            end
            i = if i < 1 then n else 1
        end
        p.cursor = i
        return
    end
    if self.grabbing then
        local ok, err = pcall(self.grabbing.move, self, dir)
        if not ok then
            self:warn(tostring(err))
        end
        return
    end
    local page = self:current()
    if page and page.focus == "tab" then
        return -- (a held key's repeat: the tab has no rows)
    end
    self.editing = nil
    local frame = self:pane()
    if not frame then
        return
    end
    -- In a side list with a search box, row 0 is the box; moving off it ends typing.
    local lo = if page and frame == page.side and searchable(page) then (if frame.controls then -1 else 0) else 1
    frame.typing = false
    frame.free = false
    -- A row may send up / down somewhere else (`jump = { [-1] = row, [1] = row }`: rows side by side in a card).
    local here = frame.items[frame.cursor]
    -- Down from a row reached by an up jump goes back to the row it came from (with its button as it was).
    local came = frame.upFrom
    if dir > 0 and came and came.to == frame.cursor and frame.items[came.from] then
        frame.upFrom = nil
        frame.cursor = came.from
        self:resetEntry()
        return
    end
    -- Up from a fold's bar goes back to the row the cursor came down to it from (with its button as it was).
    local down = frame.downFrom
    if dir < 0 and down and frame.foldAt and frame.cursor == frame.foldAt and frame.items[down.from] then
        frame.downFrom = nil
        frame.cursor = down.from
        self:resetEntry()
        return
    end
    local was = frame.cursor
    local function landed()
        -- Down onto a fold's bar from above it: remember where from.
        if dir > 0 and frame.foldAt and frame.cursor == frame.foldAt and was < frame.foldAt then
            frame.downFrom = { from = was }
        end
        self:resetEntry()
    end
    local to = here and here.jump and here.jump[dir]
    if to == frame.cursor then
        return -- (a row that stops the keys going that way)
    end
    if to and frame.items[to] and selectable(frame.items[to]) then
        frame.upFrom = if dir < 0 then { to = to, from = frame.cursor } else nil
        frame.cursor = to
        landed()
        return
    end
    frame.upFrom = nil
    -- Past the last row comes the first again, and before the first the last (not on a page with a fold: up from its
    -- top stays there, rather than going round to the bar at its foot).
    local n = #frame.items
    local i = frame.cursor
    for _ = 0, n do
        i += dir
        -- (nor on a drawer page: up from the player's top stays there, not round to its settings)
        if (i < lo or i > n) and (held or frame.foldAt ~= nil or (frame == page and isDrawer(page))) then
            return -- a held key stops at the end; a press goes round
        end
        if i < lo then
            i = n
        elseif i > n then
            i = lo
        end
        if i == -1 and frame.controls then
            -- Up into the buttons over the list: onto the last one (the pencil), whatever was picked before.
            frame.topAt = #frame.controls
            frame.topIcon = frame.controls[#frame.controls].icon
        end
        if i <= 0 or (selectable(frame.items[i]) and not (frame == page and folded(self, frame, i))) then
            frame.cursor = i
            landed()
            return
        end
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
    elseif item.kind == "slider" then
        -- Changes at once (no draft): left / right move it a step.
        local ok, now = pcall(item.get)
        if ok and type(now) == "number" then
            local lo, hi = item.min or 0, item.max or 1
            local step = (if type(item.step) == "function" then item.step() else item.step) or (hi - lo) / 20
            local v = math.clamp(math.floor((now + dir * step) / step + 0.5) * step, lo, hi)
            if v ~= now then
                pcall(item.set, v)
            end
        end
    elseif item.kind == "buttons" then
        local key = item.text
        local to = nextButton(item, self.buttonAt[key] or 1, dir)
        if to then
            self.buttonAt[key] = to
        end
    elseif item.kind == "toggle" then
        if dimmed(item) then
            self:warn(resolve(item.dimWhy) or "Not available right now")
            return
        end
        -- Right is on, left is off: holding the key can't flip it back and forth.
        local ok, now = pcall(item.get)
        if ok and now ~= (dir > 0) then
            pcall(item.set, dir > 0)
        end
    end
end

function Menu:activate()
    local item = self:selected()
    if not item then
        return
    end
    if dimmed(item) then
        self:warn(resolve(item.dimWhy) or "Not available right now")
        return
    end
    if item.kind == nil and item.run and item.icon then
        -- One of a side list's buttons (`side.controls`).
        local ok, err = pcall(item.run, self)
        if not ok then
            self:warn("Failed: " .. tostring(err))
        end
        return
    end
    if item.kind == "search" then
        -- Enter starts typing; Enter while typing goes to the first song found.
        local list = self:pane()
        if list.typing then
            list.typing = false
            list.cursor = firstSelectable(list.items, 1, 1) or 0
        else
            list.typing = true
        end
        return
    end
    if item.kind == "fold" then
        self:move(1) -- (the bar opens as it's picked: Enter goes into what it opened)
        return
    end
    if item.kind == "slider" then
        -- Enter starts changing it (left / right), Enter again ends.
        if self.editing == item then
            self.editing = nil
        else
            self.editing = item
        end
        return
    end
    if item.kind == "action" then
        local ok, err = pcall(item.run, self)
        if not ok then
            self:warn("Failed: " .. tostring(err))
        end
    elseif item.kind == "page" then
        self:push(item.page)
    elseif item.kind == "buttons" then
        local b = item.buttons[self.buttonAt[item.text] or 1]
        if b then
            -- (which button was pressed, and when: a card that draws its own buttons (the music player's) pulses it)
            self.buttonPulse = { text = item.text, index = self.buttonAt[item.text] or 1, at = os.clock() }
            local ok, err = pcall(b.run, self)
            if not ok then
                self:warn("Failed: " .. tostring(err))
            end
        end
    elseif item.kind == "toggle" then
        local ok, now = pcall(item.get)
        if ok then
            pcall(item.set, not now)
        end
    elseif item.kind == "number" then
        local draft = self:draftOf(item)
        if self.typed ~= "" then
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
end

function Menu:back()
    if self.editing then
        self.editing = nil
        return
    end
    local frame = self:current()
    if frame and frame.focus == "side" then
        local list = frame.side
        local q = list and list.query or ""
        if list and list.typing then
            -- Typing: a letter off; with none left, typing ends.
            if q ~= "" then
                self:search(q:sub(1, -2))
            else
                list.typing = false
            end
            return
        end
        if isDrawer(frame) then
            -- Back from a drawer's list tucks the drawer away (with several, onto its tab).
            self:setDrawer(false)
            if frame.focus == "tab" then
                return
            end
        end
        self:focus("main")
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
    local q = self.prompt
    if q and q.kind == "confirm" then
        if action == "select" then
            if q.pick == 1 then
                self:promptDone()
            else
                self.prompt = nil
            end
        elseif action == "back" or action == "context" then
            self.prompt = nil
        elseif action == "increase" or action == "decrease" or action == "up" or action == "down" then
            q.pick = 3 - q.pick
        end
        return
    end
    if self.prompt then
        if action == "select" then
            self:promptDone()
        elseif action == "back" then
            local t = self.prompt.text
            if t ~= "" then
                self.prompt.text = t:sub(1, -2)
            else
                self.prompt = nil
            end
        end
        return
    end
    local p = self.popup
    if p then
        if action == "up" then
            self:move(-1)
        elseif action == "down" then
            self:move(1)
        elseif action == "select" or (action == "increase" and p.options[p.cursor] and p.options[p.cursor].more) then
            self:popupPick()
        elseif action == "back" or action == "decrease" then
            self.popup = p.parent
        elseif action == "context" then
            self.popup = nil
        end
        return
    end
    if self.grabbing then
        if action == "up" then
            self:move(-1)
        elseif action == "down" then
            self:move(1)
        elseif action == "select" or action == "back" then
            self:drop()
        end
        return
    end
    if action == "prev_tab" or action == "next_tab" then
        self:stepTab(if action == "next_tab" then 1 else -1)
        return
    end
    local top = self:current()
    if top and top.focus == "tab" then
        local n = if top.page.drawers then #top.page.drawers else 1
        if action == "up" or action == "down" then
            -- (lit only: the drawer shown stays as it is until Enter)
            self.tabAt = math.clamp((self.tabAt or 1) + (if action == "down" then 1 else -1), 1, n)
            self.lastTab = self.tabAt
        elseif action == "select" then
            self:openTab(self.tabAt or 1)
        elseif action == "decrease" then
            if self:drawerOut() and (self.tabAt or 1) == (self.drawerAt or 1) then
                self:focus("side") -- (left again: into the open drawer's list)
            end
        elseif action == "increase" or action == "back" then
            if self:drawerOut() then
                self:setDrawer(false)
            else
                self:focus("main")
            end
        end
        return
    end
    if action == "up" then
        self:move(-1)
    elseif action == "down" then
        self:move(1)
    elseif action == "increase" or action == "decrease" then
        self:sideways(if action == "increase" then 1 else -1)
    elseif action == "select" then
        self:activate()
    elseif action == "back" then
        self:back()
    else
        -- A row's own keys: `on = { [action] = function(menu, item) }`, shown in the hints with `onLabel`.
        local item = self:selected()
        local run = item and item.on and item.on[action]
        if run then
            local ok, err = pcall(run, self, item)
            if not ok then
                self:warn(tostring(err))
            end
        end
    end
end

-- Into a page's side list (a drawer comes out), on its search box when it has one.
function Menu:intoList(frame)
    self:focus("side")
    if frame.focus == "side" and isDrawer(frame) and searchable(frame) then
        -- Back on the row it was on last (the search box the first time).
        local list = frame.side
        local mem = list.memCursor
        if mem and mem > 0 and list.items[mem] and selectable(list.items[mem]) then
            list.cursor = mem
        elseif mem == -1 and list.controls then
            list.cursor = -1
        else
            list.cursor = 0
        end
        list.typing = false
        list.free = false
    end
end

-- Left / right. On a page with a side list they move between the page and the list (right to the list, left back),
-- except on a row of buttons (they pick a button; past the last one comes the list) and a slider being changed;
-- its settings are switched with Enter alone. On other pages they change the row as before.
function Menu:sideways(dir: number)
    local frame = self:current()
    if not frame then
        return
    end
    local item = self:selected()
    if self.editing and item == self.editing then
        self:nudge(dir)
        return
    end
    -- A row may send left / right to a row beside it (`onLeft` / `onRight`; a buttons row once past its end button).
    if frame.focus ~= "side" and item then
        local edge = if dir > 0 then item.onRight else item.onLeft
        if edge then
            local past = true
            if item.kind == "buttons" then
                past = nextButton(item, self.buttonAt[item.text] or 1, dir) == nil
            end
            if past then
                self.editing = nil
                pcall(edge, self)
                self:resetEntry()
                return
            end
        end
    end
    if not frame.side then
        self:nudge(dir)
        return
    end
    -- The list's side: right of the page, or left for a drawer (whose tab comes first: left goes onto it, opening it).
    local toList = if isDrawer(frame) or frame.page.side.left then -1 else 1
    if frame.focus == "side" and frame.side.cursor == -1 and frame.side.controls then
        -- The buttons over the list: left / right pick between them (past the last one as from any row).
        local list = frame.side
        local to = (list.topAt or 1) + dir
        if to >= 1 and to <= #list.controls then
            list.topAt = to
            list.topIcon = list.controls[to].icon
            return
        end
    end
    if frame.focus == "side" then
        if dir == -toList then
            if isDrawer(frame) then
                self:setDrawer(false, true) -- (and back to the page)
            else
                self:focus("main")
            end
        elseif isDrawer(frame) and frame.page.drawers then
            self:toTabs() -- (left from a drawer's list: onto its tabs, to switch)
        end
        return
    end
    if item and item.kind == "buttons" then
        local past = nextButton(item, self.buttonAt[item.text] or 1, toList) == nil
        if dir == toList and past then
            if frame.page.drawers then
                self:toTabs()
            else
                self:intoList(frame)
            end
        else
            self:nudge(dir)
        end
        return
    end
    if dir == toList then
        -- (a drawer's list opens from any of the page's rows: the player's and its settings; with several drawers,
        -- onto their tabs first, which open with Enter)
        if frame.page.drawers then
            self:toTabs()
        else
            self:intoList(frame)
        end
    end
end

-- Repeats a held up / down; called each frame.
function Menu:repeatHeld(now: number)
    local h = self.hold
    if not h then
        return
    end
    if now - h.since > HOLD_LIMIT then
        self.hold = nil
        return
    end
    if now >= h.nextAt then
        if h.action == "increase" or h.action == "decrease" then
            -- (left / right held on a slider being changed, a number or a row of buttons: it keeps going; on any
            -- other row it does what it does once)
            local item = self:selected()
            local slides = item ~= nil and (item.kind == "number" or item.kind == "buttons"
                or (item.kind == "slider" and (self.editing == item or not item.inCard)))
            if not slides then
                self.hold = nil
                return
            end
            self:actNow(h.action)
            h.nextAt = now + (if item.kind == "number" then HOLD_EVERY else HOLD_SLIDE)
            return
        end
        local spot = self:spot()
        self:move(if h.action == "up" then -1 else 1, true)
        if self:spot() ~= spot then
            menuSound("move")
        end
        h.nextAt = now + (if now - h.since > HOLD_SPEEDUP_AFTER then HOLD_FAST else HOLD_EVERY)
    end
end

-- A slider's bar dragged with the pointer held down: it follows the pointer (at most every DRAG_EVERY), and once more
-- where it's let go.
function Menu:dragNow(now: number, final: boolean?)
    local d = self.dragging
    if not d then
        return
    end
    local cx, cy = self:cursorAt()
    if not cx or cx == d.x or (not final and now - d.at < DRAG_EVERY) then
        return
    end
    d.x, d.at = cx, now
    local ok, err = pcall(d.hit.run, self, cx, cy)
    if not ok then
        self:warn(tostring(err))
        self.dragging = nil
    end
end

function Menu:dragEnd()
    self:dragNow(os.clock(), true)
    self.dragging = nil
end

-- Call from an onClientKey handler.
-- Typing in a side list's search box (`side.search`): letters, digits, the space bar and a few signs. Typing goes to
-- the list from either panel; Backspace takes a letter off (and goes back to the page once the box is empty).
local TYPED_SIGNS = { ["-"] = true, ["."] = true, ["'"] = true, [","] = true, ["/"] = true, ["="] = true }
local MAX_QUERY = 40

function Menu:search(query: string)
    local frame = self:current()
    if not frame or not frame.side then
        return
    end
    frame.side.query = query
    frame.side.scroll = 0
    self:build(frame)
    frame.side.cursor = 0 -- (on the box, still typing)
end

function Menu:typeChar(key: string): boolean
    local p = self.prompt
    if p then
        if p.kind ~= "name" then
            return false
        end
        -- (Space types a space here, so Enter finishes the name)
        if key == "enter" then
            self:act("select")
            return true
        end
        local ch
        if key == "space" then
            ch = " "
        elseif #key == 1 and (key:match("%a") or key:match("%d")
            or (TYPED_SIGNS[key] and self.keys[key] == nil)) then
            ch = key
        end
        if not ch then
            return false
        end
        if #p.text < MAX_NAME and not (ch == " " and (p.text == "" or p.text:sub(-1) == " ")) then
            p.text ..= ch
        end
        return true
    end
    if self.popup then
        return false
    end
    local frame = self:current()
    if not (searchable(frame) and frame.focus == "side" and frame.side.typing) then
        return false
    end
    -- (Space types a space here, so Enter ends the typing)
    if key == "enter" then
        self:act("select")
        return true
    end
    local ch
    if key == "space" then
        ch = " "
    elseif #key == 1 and (key:match("%a") or key:match("%d") or TYPED_SIGNS[key]) then
        ch = key
    end
    if not ch then
        return false
    end
    local q = frame.side.query or ""
    if #q >= MAX_QUERY or (ch == " " and (q == "" or q:sub(-1) == " ")) then
        return true
    end
    self.editing = nil
    self:search(q .. ch)
    return true
end

-- The mouse (a game build with mouse-and-seek.patch): left click picks what's under the cursor, right click goes
-- back, the wheel scrolls the list under it or changes the slider under it. `hits` are the frame's clickable areas.
local MOUSE_KEYS = { mouse1 = true, mouse2 = true, mouse3 = true, wheel_up = true, wheel_dn = true }

function Menu:cursorAt(): (number?, number?)
    if not getCursor then
        return nil, nil
    end
    local ok, c = pcall(getCursor)
    if ok and c then
        return c.x, c.y
    end
    return nil, nil
end

function Menu:hitAt(cx: number, cy: number, want: string)
    for i = #self.hits, 1, -1 do
        local h = self.hits[i]
        if h[want] and cx >= h.x and cx < h.x + h.w and cy >= h.y and cy < h.y + h.h then
            return h
        end
    end
    return nil
end

-- `drag`: held down and moved, the pointer keeps running `run` where it is (a slider's bar).
function Menu:addHit(x: number, y: number, w: number, h: number, run: any?, wheel: any?, hover: any?, drag: boolean?)
    local hit = { x = x, y = y, w = w, h = h, run = run, wheel = wheel, hover = hover, drag = drag }
    table.insert(self.hits, hit)
    return hit
end

-- A moved cursor picks what's under it (a row, or one of the card's buttons), as the arrows would.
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
    local h = self:hitAt(cx, cy, "hover")
    if h then
        pcall(h.hover, self)
    end
end

-- Whether a left click now lands on something it does (a row, a button).
function Menu:clickable(): boolean
    local cx, cy = self:cursorAt()
    return cx ~= nil and self:hitAt(cx, cy, "run") ~= nil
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
    local cx, cy = self:cursorAt()
    if self.grabbing and (key == "mouse1" or key == "mouse2") then
        self:drop()
        return
    end
    if key == "mouse2" then
        -- A right click: a dropdown or the name box closes; on a row with options (`on.context`) they open; else back.
        if self.prompt then
            self.prompt = nil
            return
        end
        if self.popup then
            self.popup = nil
            return
        end
        local h = cx and self:hitAt(cx, cy, "context")
        if h then
            local ok, err = pcall(h.context, self)
            if not ok then
                self:warn(tostring(err))
            end
            return
        end
        self:back()
        return
    end
    if not cx then
        return
    end
    if key == "mouse1" then
        local h = self:hitAt(cx, cy, "run")
        if h then
            local ok, err = pcall(h.run, self, cx, cy)
            if not ok then
                self:warn(tostring(err))
            end
            if h.drag then
                self.dragging = { hit = h, x = cx, at = os.clock() }
            end
        end
    elseif key == "wheel_up" or key == "wheel_dn" then
        local h = self:hitAt(cx, cy, "wheel")
        if h then
            pcall(h.wheel, self, if key == "wheel_up" then 1 else -1, cx, cy)
        end
    end
end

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
        elseif key == "mouse1" then
            self:dragEnd()
        end
        if down and self.isOpen then
            self:mouse(key)
        end
        return
    end
    if down then
        self.usingPad = isPad(key)
        if self.isOpen and self:typeChar(key) then
            return
        end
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
        if self.hold and self.hold.key == key then
            self.hold = nil
        end
        return
    end
    if action == "up" or action == "down" or action == "increase" or action == "decrease" then
        if self.hold and self.hold.key == key then
            return -- the system's own key repeat: the menu repeats it already
        end
        local now = os.clock()
        self.hold = { action = action, key = key, since = now, nextAt = now + HOLD_DELAY }
    end
    if (action == "increase" or action == "decrease") and self.holdStart == nil then
        self.holdStart = os.clock()
    end
    self:act(action)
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
    elseif item.kind == "slider" then
        local ok, now = pcall(item.get)
        now = if ok and type(now) == "number" then now else 0
        local text = if item.format then item.format(now) else tostring(now)
        local editing = isSel and self.editing == item
        return (if editing then "< " .. text .. " >" else text), if editing then C.white else C.pale
    elseif item.kind == "page" then
        return ">", C.teal
    elseif item.kind == "buttons" then
        local at = self.buttonAt[item.text] or 1
        local parts = {}
        for i, b in ipairs(item.buttons) do
            local label = resolve(b.label) or "?"
            table.insert(parts, if isSel and i == at then "[ " .. label .. " ]" else label)
        end
        return table.concat(parts, "   "), if isSel then C.white else C.pale
    elseif item.kind == "action" then
        local v = resolve(item.value)
        if v then
            local hot = item.hot
            if type(hot) == "function" then
                hot = hot()
            end
            return v, if dimmed(item) then C.dim elseif hot then C.draft else C.teal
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

-- The controller's buttons and the keyboard's keys as pictures (`icons/btn_*.png`; the controller's are Zacksly's
-- "Xbox Series" / "PS5 Button Icons and Controls", CC BY 3.0, zacksly.itch.io): which picture, and how much of its
-- width the picture's drawing takes (its ring or its shape; the rest is clear around it).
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

-- A hint's or a shortcut's name as wide as the game draws it: each capital's own width (the menus' font, Saira
-- Condensed), per 1 of draw.text's size (TEXT_EM: the font's em to the size, measured on screen), not textWidth's rough guess.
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

-- A key cap (pale box, dark letters; the D-pad, a stick or an arrow key as its symbol) followed by its label, at `f` of
-- the hint size; returns the x after it. With `on` false it only measures.
local function hint(x: number, y: number, key: string, label: string, f: number, on: boolean): number
    local size = math.max(HINT_SIZE * f, 6)
    local kw = symbolCap(key, x, y, HINT_H * f, size, on)
    if not kw then
        local k = cap(key)
        kw = math.max(textWidth(k, size) + px(10) * f, px(22) * f)
        if on then
            draw.rect(x, y, kw, HINT_H * f, C.pale)
            draw.text(k, x + kw / 2, y + px(2) * f, C.ink, { size = size, align = "center" })
        end
    end
    x += kw + px(6) * f
    if label ~= "" then
        if on then
            draw.text(label, x, y + px(2) * f, C.white, { size = size })
        end
        x += capsWidth(label, size)
    end
    return x + px(16) * f
end

function Menu:hints(x: number, y: number, f: number, on: boolean): number
    local pad = self.usingPad and next(self.padFor) ~= nil
    local k = if pad then self.padFor else self.keyFor
    local pair = px(10) * f
    -- (the keyboard's arrow keys for all four ways: one symbol of them)
    local arrows = not pad and k.up == "up" and k.down == "down" and k.decrease == "left" and k.increase == "right"
    if pad and k.up then
        -- One D-pad (moving, and changing a row's value as well)
        x = hint(x, y, k.up, "MOVE", f, on)
    elseif arrows then
        x = hint(x, y, "kb_arrows", "MOVE", f, on)
    elseif k.up and k.down then
        x = hint(x, y, k.up, "", f, on) - pair
        x = hint(x, y, k.down, "MOVE", f, on)
    end
    local frame = self:current()
    if not pad and not arrows and k.decrease and k.increase then
        x = hint(x, y, k.decrease, "", f, on) - pair
        local sel = self:selected()
        local label = "CHANGE"
        if frame and frame.side and not (self.editing and sel == self.editing) then
            local spec = frame.page.side
            label = if frame.focus == "side" or frame.focus == "tab"
                then (spec.backLabel or (if isDrawer(frame) then "PLAYER" else "SETTINGS"))
                else (spec.toLabel or "SONGS")
            if sel and sel.kind == "buttons" and frame.focus == nil then
                label = "BUTTONS / SONGS"
            end
        end
        x = hint(x, y, k.increase, label, f, on)
    end
    if k.select then
        x = hint(x, y, k.select, "SELECT", f, on)
    end
    if k.back then
        x = hint(x, y, k.back, if self.popup or self.prompt then "CLOSE" else "BACK", f, on)
    end
    if self.popup or self.prompt then
        return x - px(16) * f
    end
    if frame and frame.side and frame.side.tabs and #frame.side.tabs > 1 and k.prev_tab and k.next_tab
        and (not isDrawer(frame) or self:drawerOut()) then
        x = hint(x, y, k.prev_tab, "", f, on) - pair
        x = hint(x, y, k.next_tab, "TABS", f, on)
    end
    local sel = self:selected()
    if sel and sel.on and sel.onLabel then
        for action, label in pairs(sel.onLabel) do
            if k[action] and sel.on[action] then
                x = hint(x, y, k[action], resolve(label) or "", f, on)
            end
        end
    end
    if k.toggle then
        x = hint(x, y, k.toggle, "CLOSE", f, on)
    end
    return x - px(16) * f
end

-- The key hints under the panel, shrunk until they fit its width and lined up with its right edge.
function Menu:drawHints(y: number, full: number?, room: number?)
    full = full or ((if SW > 0 then SX + SW else X + W) - X)
    local width = self:hints(0, y, 1, false)
    local f = math.min(HINT_MOST, (room or full) * 0.92 / math.max(width, 1))
    width = self:hints(0, y, f, false)
    self:hints(X + full - width, y, f, true)
end

-- Keeps a list's cursor in view, with `visible` rows.
-- The rows a list's panel draws (not a card's own rows, drawn in the card), as indices into its items.
local function panelRows(list): { number }
    local order = {}
    for i, it in ipairs(list.items) do
        -- (a fold's bar is drawn on its own, and the rows after it in their own panel under it)
        if not it.inCard and it.kind ~= "fold" and not (list.foldAt and i < list.foldAt) then
            table.insert(order, i)
        end
    end
    return order
end

-- Scrolls the list so its cursor is in view. `scroll` counts the panel's rows (a card's rows take no room); with the
-- cursor in the card, the panel shows its top.
local function follow(list, visible: number, order: { number })
    local items = list.items
    local n = #order
    if list.free then
        -- Scrolled by the mouse wheel: the view stays where it was put until a key moves the cursor.
        list.scroll = math.clamp(list.scroll, 0, math.max(n - visible, 0))
        return
    end
    local at = table.find(order, list.cursor)
    if at == nil then
        list.scroll = 0
        return
    end
    if at < list.scroll + 1 then
        list.scroll = at - 1
    elseif at > list.scroll + visible then
        list.scroll = at - visible
    end
    -- Keep a section header in view above the first selectable row.
    if list.scroll > 0 and items[order[list.scroll]] and items[order[list.scroll]].kind == "header"
        and at - list.scroll + 1 <= visible then
        list.scroll -= 1
    end
    list.scroll = math.clamp(list.scroll, 0, math.max(n - visible, 0))
end

-- A panel's top edge: bright and thicker on the window being used, a faint teal line on the others.
function Menu:topLine(x: number, y: number, w: number, lit: boolean)
    if lit then
        draw.rect(x, y, w, px(3), C.pale)
        draw.rect(x, y + px(3), w, px(6), C.tealGlow)
    else
        draw.rect(x, y, w, px(2), C.tealLine)
    end
end

-- Draws a panel of rows: `list` = { items, cursor, scroll } at x, y, w wide, `visible` rows tall (`rows` makes it
-- that many tall whatever it holds). `focused` false draws the cursor faintly (the keys are in the other panel).
function Menu:drawRows(list, x: number, y0: number, w: number, visible: number, focused: boolean, rows: number?,
    height: number?, rowH: number?, pad: number?, noBar: boolean?)
    local ROW_H = rowH or ROW_H -- (a list may stretch or squeeze its rows a little to fill its panel)
    local textY = math.floor((ROW_H - px(34)) / 2) + px(6)
    offDimmed(self, list)
    local items = list.items
    local order = panelRows(list)
    follow(list, visible, order)
    local shown = rows or math.min(#order, visible)
    local panelH = height or (shown * ROW_H + px(16))
    draw.rect(x, y0, w, panelH, C.panel)
    -- (a fold's rows are part of their page's window: no top line or border of their own)
    if not self.noBorder then
        self:topLine(x, y0, w, self.lit == list)
        border(x, y0, w, panelH)
    end
    local top = y0 + px(8) + (pad or 0) -- (`pad`: room above the rows, as for a search box)
    local y = top
    local perChar = textWidth("x", ROW_SIZE)
    list.rects = {} -- (where each row is drawn: a dropdown opens under it)
    -- The mouse: the wheel over the panel scrolls it (a slider row's own wheel comes first).
    self:addHit(x, y0, w, panelH, nil, function(m, dir)
        list.scroll -= dir * 3
        list.free = true
    end)
    for at = list.scroll + 1, math.min(#order, list.scroll + visible) do
        local i = order[at]
        local item = items[i]
        local isSel = focused and i == list.cursor
        list.rects[i] = { x = x, y = y, w = w, h = ROW_H }
        if selectable(item) then
            -- A click picks the row and does what Enter does (a slider takes the value under the cursor).
            local rowY = y
            local rowHit = self:addHit(x, rowY, w, ROW_H, function(m, cx)
                local page = m:current()
                if not page then
                    return
                end
                page.focus = if list == page.side then "side" else nil
                list.cursor, list.typing, list.free = i, false, false
                m.editing = nil
                if item.kind == "slider" then
                    local bx, bw = x + w * 0.3, w * 0.7 - px(140)
                    if cx >= bx - px(8) and cx <= bx + bw + px(8) then
                        local lo, hi = item.min or 0, item.max or 1
                        local step = item.step or (hi - lo) / 20
                        local v = lo + math.clamp((cx - bx) / bw, 0, 1) * (hi - lo)
                        pcall(item.set, math.clamp(math.floor(v / step + 0.5) * step, lo, hi))
                    end
                    return
                end
                m:activate()
            end, if item.kind == "slider" then function(m, dir)
                local ok, now = pcall(item.get)
                if ok and type(now) == "number" then
                    local lo, hi = item.min or 0, item.max or 1
                    local step = item.step or (hi - lo) / 20
                    pcall(item.set, math.clamp(math.floor((now + dir * step) / step + 0.5) * step, lo, hi))
                end
            end else nil, function(m)
                -- Pointing at the row picks it (and its panel), as the arrows would.
                local page = m:current()
                if not page or (page.side and page.side.typing) then
                    return
                end
                local focus = if list == page.side then "side" else nil
                if page.focus ~= focus or list.cursor ~= i then
                    page.focus = focus
                    list.cursor = i
                    m.editing = nil
                end
            end)
            -- A right click on a row with options (`on.context`) picks it and opens them.
            if item.on and item.on.context then
                rowHit.context = function(m)
                    local page = m:current()
                    if not page then
                        return
                    end
                    page.focus = if list == page.side then "side" else nil
                    list.cursor, list.typing, list.free = i, false, false
                    m.editing = nil
                    item.on.context(m, item)
                end
            end
        end
        if item.kind == "header" then
            draw.text(string.upper(textOf(item)), x + px(20), y + px(12), C.teal, { size = HEAD_SIZE })
            draw.rect(x + px(20), y + ROW_H - px(3), w - px(40), 1, C.tealLine)
        else
            if isSel then
                glow(x + px(6), y + px(2), w - px(12), ROW_H - px(4))
            elseif i == list.cursor then
                draw.rect(x + px(6), y + px(2), px(4), ROW_H - px(4), C.tealLine)
            end
            local color = if item.kind == "label" or dimmed(item) then C.dim else C.white
            local value, vcolor = self:rowValue(item, isSel)
            -- The name gets the left of the row and the value the right, each clipped to its part so they never meet.
            local nameRoom = if value then w * 0.6 - px(30) else w - px(48)
            if item.kind == "toggle" then
                local ok, on = pcall(item.get)
                local dim = dimmed(item)
                local sw = Switch.draw(tostring(list) .. ":" .. textOf(item), x + w - px(24), y + ROW_H / 2,
                    ROW_H * 0.56, ok and on == true, if dim then C.switchDim else C.switch)
                if isSel and not dim then
                    switchPulse(x + w - px(24), y + ROW_H / 2, ROW_H * 0.56, sw)
                end
                nameRoom = w - px(48) - sw - px(12)
            end
            if item.kind == "slider" then
                nameRoom = w * 0.3 - px(30)
            end
            local valueRoom = w * 0.4 - px(30)
            local nameX = x + px(24)
            local markS = math.floor(ROW_SIZE * 1.1)
            if item.mark then
                -- A mark at the row's right end (`mark`: an icon's name, as "check"; `markColor`).
                nameRoom -= markS + px(12)
            end
            if item.icon then
                -- The row's icon left of its name (a favourite's heart).
                local is = math.floor(ROW_SIZE * 0.95)
                rowIcon(item.icon, nameX, math.floor(y + (ROW_H - is) / 2), is, item.iconColor or C.pink)
                nameX += is + px(8)
                nameRoom -= is + px(8)
            end
            if item.thumb ~= nil then
                -- A small 16:9 preview left of its name (`thumb`: a texture id; false: its frame only, none yet).
                local th = ROW_H - px(8)
                local tw = math.floor(th * 16 / 9)
                local ty = math.floor(y + px(4))
                draw.rect(nameX, ty, tw, th, tocolor(0, 0, 0, 0x66))
                if type(item.thumb) == "string" then
                    pcall(draw.image, nameX, ty, tw, th, item.thumb)
                end
                if isSel then
                    border(nameX, ty, tw, th)
                end
                nameX += tw + px(14)
                nameRoom -= tw + px(14)
            end
            rowText(textOf(item), textOf(item), nameX, y + textY, nameRoom, color, ROW_SIZE, nil, isSel,
                px(1))
            if item.kind == "slider" then
                -- The bar between the row's name and its value.
                local ok, now = pcall(item.get)
                now = if ok and type(now) == "number" then now else 0
                local lo, hi = item.min or 0, item.max or 1
                local t = math.clamp((now - lo) / math.max(hi - lo, 1e-9), 0, 1)
                local editing = isSel and self.editing == item
                local bx, bw = x + w * 0.3, w * 0.7 - px(140)
                local by = y + ROW_H / 2 - px(3)
                draw.rect(bx, by, bw, px(6), C.tealLine)
                draw.rect(bx, by, bw * t, px(6), if editing then C.white elseif isSel then C.pale else C.teal)
                draw.rect(bx + bw * t - px(3), by - px(5), px(6), px(16), if editing or isSel then C.white else C.pale)
            end
            if item.mark then
                rowIcon(item.mark, x + w - px(24) - markS, math.floor(y + (ROW_H - markS) / 2), markS,
                    item.markColor or C.draft)
            elseif value then
                rowText(textOf(item), value, x + w - px(24), y + textY, valueRoom, vcolor, ROW_SIZE,
                    "right", isSel and item.kind == "action", px(1))
            end
        end
        y += ROW_H
    end
    -- Scroll bar (not while a fold is still opening: `noBar`).
    if #order > visible and not noBar then
        local trackH = if rows and rowH then rows * ROW_H else panelH - px(16) - (pad or 0)
        local barH = math.max(trackH * visible / #order, px(20))
        local barY = top + (trackH - barH) * list.scroll / (#order - visible)
        draw.rect(x + w - px(6), top, 2, trackH, C.tealLine)
        draw.rect(x + w - px(7), barY, px(4), barH, C.teal)
    end
    return panelH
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
local MARQUEE_HOLD, MARQUEE_SPEED, MARQUEE_END = 2.0, 40, 3.5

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

-- The strip under the panels: the status line for a while after a change, else the picked row's description.
function Menu:drawStrip(x: number, sy: number, w: number, clipAt: number, now: number)
    draw.rect(x, sy, w, DESC_H, C.strip)
    border(x, sy, w, DESC_H)
    local s = self.status
    local line, lcolor
    if s and now < s.untilTime then
        line, lcolor = s.text, s.color
    elseif self.prompt then
        line, lcolor = nil, C.teal
    elseif self.popup and self.popup.options[self.popup.cursor] then
        self.status = nil
        line, lcolor = resolve(self.popup.options[self.popup.cursor].desc), C.teal
    else
        self.status = nil
        local item = self:selected()
        line = item and resolve(item.desc)
        if item and item.kind == "number" and self.typed == "" and line == nil then
            line = "Type an exact amount with the number keys, or hold " .. cap(self.keyFor.decrease or "left")
                .. " / " .. cap(self.keyFor.increase or "right")
        end
        if item and item.kind == "slider" and self.editing ~= item and line then
            line = line .. "  (" .. cap(self.keyFor.select or "space") .. " to change)"
        end
        lcolor = C.teal
    end
    if line then
        local size = math.min(HINT_SIZE + 1, 128)
        self:drawMarquee(line, x + px(20), sy + px(8), x + px(5), x + w - px(5), x + w - px(20), lcolor, size, now)
    end
end

-- A side list's tabs: a row of chips at x, y (w wide, h tall), the shown one bright; when they don't all fit, the row
-- slides along to keep the shown one in view. A click shows a tab; the wheel over them steps through them.
function Menu:drawTabs(list, x: number, y: number, w: number, h: number, focused: boolean, side)
    local names = list.tabs
    local fs = fontSize(13)
    local gap = px(6)
    -- The list's buttons (`side.controls`): those at the right end take room from the tabs; a "tab" one (the red X)
    -- goes in the shown tab's chip.
    local inTab, inTabAt = nil, 0
    local right = {}
    for i, c in ipairs(list.controls or {}) do
        if c.place == "tab" then
            inTab, inTabAt = c, i
        else
            table.insert(right, i)
        end
    end
    local cs = h + px(2)
    local cx0 = x + w - #right * (cs + gap) + gap
    for k, ci in ipairs(right) do
        local c = list.controls[ci]
        local bx = cx0 + (k - 1) * (cs + gap)
        local by = y - px(1)
        local picked = focused and list.cursor == -1 and list.topAt == ci
        local on = resolve(c.on) == "true"
        -- On (edit mode): a teal button. Picked: a thick white ring round it and the glow, so it shows either way.
        draw.rect(bx, by, cs, cs, if on then C.teal else C.strip)
        outline(bx, by, cs, cs, if on then C.pale else C.tealLine)
        if picked then
            glow(bx - px(4), by - px(2), cs + px(8), cs + px(4))
            local r = math.max(px(3), 2)
            for k = 1, r do
                outline(bx - px(3) - k + 1, by - px(3) - k + 1, cs + (px(3) + k - 1) * 2, cs + (px(3) + k - 1) * 2,
                    C.white)
            end
        end
        local is = math.floor(cs * 0.6)
        rowIcon(c.icon, bx + (cs - is) / 2, by + (cs - is) / 2, is, if on then C.ink else C.white)
        self:addHit(bx, by, cs, cs, function(m)
            local ok, err = pcall(c.run, m)
            if not ok then
                m:warn(tostring(err))
            end
        end, nil, function(m)
            local page = m:current()
            if page and page.side == list and not list.typing then
                page.focus = "side"
                list.cursor, list.topAt = -1, ci
                list.topIcon = c.icon
            end
        end)
    end
    if #right > 0 then
        w -= #right * (cs + gap) + px(4)
    end
    -- The keys that switch tabs either side of them, as their button pictures (the gamepad's after a gamepad press:
    -- LB / RB, or L1 / R1 on a PlayStation controller; the keyboard's [ and ]), else caps; a click on one switches too.
    if #names > 1 and (self.keyFor.prev_tab or self.padFor.prev_tab) then
        local ks = fontSize(12)
        for k, action in ipairs({ "prev_tab", "next_tab" }) do
            local key = (if self.usingPad then self.padFor[action] else nil) or self.keyFor[action]
                or self.padFor[action]
            -- (the picture's box as tall as the row)
            local s = (h - px(2)) / 1.5
            local pictured = key and iconCap(key, 0, 0, s, false)
            local label = self:keyName(action)
            local kw = if pictured then math.floor(pictured + 0.5)
                else math.floor(math.max(textWidth(label, ks) + px(12), px(26)))
            local kx = if k == 1 then x else x + w - kw
            if not (pictured and iconCap(key :: string, kx, y + (h - s) / 2, s, true)) then
                local ky = y + px(4)
                local kh = h - px(8)
                draw.rect(kx, ky, kw, kh, C.pale)
                draw.text(label, kx + kw / 2, ky + (kh - ks) / 2, C.ink, { size = ks, align = "center" })
            end
            local dir = if k == 1 then -1 else 1
            self:addHit(kx, y, kw, h, function(m)
                m:setTab((list.tab or 1) + dir)
            end, nil, function() end)
            if k == 1 then
                x += kw + gap + px(6)
                w -= kw + gap + px(6)
            else
                w -= kw + gap + px(6)
            end
        end
    end
    -- In edit mode every tab with an X (`side.xTab(menu, i)`) keeps room for it, so a tab doesn't grow as it's shown.
    local xw = h
    local function hasX(i: number): boolean
        if side and side.xTab then
            local ok, v = pcall(side.xTab, self, i)
            return ok and v == true
        end
        return inTab ~= nil and i == (list.tab or 1)
    end
    local rightN = 0
    if side and side.rightTabs then
        local rt = side.rightTabs
        if type(rt) == "function" then
            local ok, v = pcall(rt, self)
            rt = if ok then v else 0
        end
        rightN = if type(rt) == "number" then math.clamp(math.floor(rt), 0, #names - 1) else 0
    end
    local firstRight = #names - rightN + 1
    -- The first tab (the main list) full size; the others (playlists...) a little smaller, set apart from it; the ones
    -- kept at the right end (the event playlists) smaller still, leaving the room to the others.
    local smallFs, smallInset = fontSize(11), px(3)
    local tinyFs, tinyInset = smallFs, smallInset -- (the same text and height as the playlists' tabs: less padding)
    local widths, total = {}, 0
    for i, name in ipairs(names) do
        local label = Format.clip(string.upper(name), 18)
        local tiny = i >= firstRight and i > 1
        local f = if i == 1 then fs elseif tiny then tinyFs else smallFs
        local inset = if tiny then tinyInset else smallInset
        widths[i] = math.floor(textWidth(label, f) * (if tiny then 0.96 else 1.05)
            + px(if i == 1 then 22 elseif tiny then 6 else 16))
            + (if hasX(i) then xw - inset * 2 else 0)
        total += widths[i] + (if i > 1 then gap else 0)
    end
    -- The last `side.rightTabs` tabs (a number, or a function giving it) stay put against the row's right end, by the
    -- next-tab key; the others run from its left end, sliding along to keep the shown one in view when they don't fit.
    local rightTotal = 0
    for i = firstRight, #names do
        rightTotal += widths[i] + (if i > firstRight then gap else 0)
    end
    local wl = if rightN > 0 then w - rightTotal - gap * 2 else w -- (the room the other tabs have)
    local pos, run = {}, 0
    for i = 1, firstRight - 1 do
        pos[i] = run
        run += widths[i] + gap
    end
    local leftTotal = math.max(run - gap, 0)
    run = 0
    for i = firstRight, #names do
        pos[i] = (w - rightTotal) + run
        run += widths[i] + gap
    end
    local at = list.tab or 1
    local offset = 0
    if leftTotal > wl then
        offset = if at < firstRight then math.clamp(pos[at] + widths[at] / 2 - wl / 2, 0, leftTotal - wl)
            else leftTotal - wl
    end
    for i, name in ipairs(names) do
        local tw = widths[i]
        local isRight = i >= firstRight
        local cx = x + pos[i] - (if isRight then 0 else offset)
        local lim = if isRight then x + w else x + wl
        if cx >= x - 1 and cx + tw <= lim + 1 then
            local ty, th, tfs = y, h, fs
            if i >= firstRight and i > 1 then
                ty, th, tfs = y + tinyInset, h - tinyInset * 2, tinyFs
            elseif i > 1 then
                ty, th, tfs = y + smallInset, h - smallInset * 2, smallFs
            end
            local txw = th
            local shown = i == at
            draw.rect(cx, ty, tw, th, if shown then C.pale else C.strip)
            if not shown then
                outline(cx, ty, tw, th, C.tealLine)
            end
            local lw = if hasX(i) then tw - txw else tw
            draw.text(Format.clip(string.upper(name), 18), cx + lw / 2, ty + (th - tfs) / 2,
                if shown then C.ink elseif focused then C.white else C.pale, { size = tfs, align = "center" })
            local index = i
            self:addHit(cx, ty, tw, th, function(m)
                m:setTab(index)
            end, function(m, dir)
                m:setTab((list.tab or 1) - dir)
            end, function() end)
            if not shown and hasX(i) then
                -- (a faint X: shown, this tab's X deletes it)
                local is = math.floor(th * 0.4)
                rowIcon("x", cx + tw - txw + (txw - is) / 2, ty + (th - is) / 2, is, C.tealLine)
            end
            if shown and inTab then
                -- The red X at the chip's right end.
                local bx = cx + tw - txw
                local picked = focused and list.cursor == -1 and list.topAt == inTabAt
                draw.rect(bx + px(2), ty + px(2), txw - px(4), th - px(4), if picked then C.bad else C.ink)
                if picked then
                    glow(bx, ty, txw, th)
                end
                local is = math.floor(th * 0.5)
                rowIcon(inTab.icon, bx + (txw - is) / 2, ty + (th - is) / 2, is, if picked then C.white else C.bad)
                local c = inTab
                self:addHit(bx, ty, txw, th, function(m)
                    local ok, err = pcall(c.run, m)
                    if not ok then
                        m:warn(tostring(err))
                    end
                end, nil, function(m)
                    local page = m:current()
                    if page and page.side == list and not list.typing then
                        page.focus = "side"
                        list.cursor, list.topAt = -1, inTabAt
                        list.topIcon = c.icon
                    end
                end)
            end
        elseif cx < x and cx + tw > x then
            draw.text("<", x - px(10), y + (h - fs) / 2, C.teal, { size = fs })
        elseif cx < lim and cx + tw > lim then
            draw.text(">", lim + px(3), y + (h - fs) / 2, C.teal, { size = fs })
        end
    end
    draw.rect(x, y + h + px(4), w, 1, C.tealLine)
end

-- A dropdown (menu:dropdown) and the name box (menu:ask), over everything; they take every click while open.
function Menu:drawOverlays(now: number)
    local p, q = self.popup, self.prompt
    if not p and not q then
        return
    end
    local vw, vh = VIEW.right - VIEW.left, VIEW.bottom - VIEW.top
    self:addHit(VIEW.left, VIEW.top, vw, vh, function(m)
        if m.prompt then
            return
        end
        m.popup = nil
    end, function() end, function() end)
    if p then
        local fs = ROW_SIZE
        local rowH = ROW_H
        local widest = 0
        for _, o in ipairs(p.options) do
            widest = math.max(widest, textWidth(resolve(o.text) or "", fs))
        end
        local titleH = if p.title then px(30) else 0
        local w = math.floor(math.max(px(240), widest * 1.05 + px(70)))
        local h = titleH + #p.options * rowH + px(12)
        local a = p.anchor or { x = X + W / 2 - w / 2, y = VIEW.top + vh / 2 - h / 2, w = 0, h = 0 }
        local x = math.floor(math.clamp(a.x + px(30), VIEW.left + px(8), VIEW.right - w - px(8)))
        local y = math.floor(a.y + a.h + px(2))
        if y + h > VIEW.bottom - px(8) then
            y = math.floor(a.y - h - px(2))
        end
        y = math.clamp(y, VIEW.top + px(8), VIEW.bottom - h - px(8))
        draw.rect(x, y, w, h, C.ink)
        draw.rect(x, y, w, h, C.popup)
        draw.rect(x, y, w, px(3), C.pale)
        border(x, y, w, h)
        if p.title then
            draw.text(Format.clip(string.upper(p.title), math.floor((w - px(32)) / textWidth("x", HEAD_SIZE))),
                x + px(16), y + px(10), C.teal, { size = HEAD_SIZE })
        end
        local ry = y + px(6) + titleH
        p.rects = {}
        for i, o in ipairs(p.options) do
            p.rects[i] = { x = x, y = ry, w = w, h = rowH }
            if i == p.cursor then
                glow(x + px(6), ry + px(2), w - px(12), rowH - px(4))
            end
            local tx = x + px(20)
            if o.icon then
                local is = math.floor(fs * 0.95)
                rowIcon(o.icon, tx, math.floor(ry + (rowH - is) / 2), is, o.iconColor or C.pink)
                tx += is + px(8)
            end
            draw.text(resolve(o.text) or "", tx, ry + math.floor((rowH - fs) / 2) - px(1),
                if o.dim then C.dim else C.white, { size = fs })
            if o.more then
                draw.text(">", x + w - px(20), ry + math.floor((rowH - fs) / 2) - px(1), C.teal,
                    { size = fs, align = "right" })
            end
            local index = i
            self:addHit(x, ry, w, rowH, function(m)
                if m.popup == p then
                    p.cursor = index
                    m:popupPick()
                end
            end, nil, function(m)
                if m.popup == p then
                    p.cursor = index
                end
            end)
            ry += rowH
        end
    end
    if q and q.kind == "confirm" then
        -- A yes / no box: see-through a little, its title and what it's about centred, CANCEL and the yes button
        -- (red) side by side under them.
        local w = px(460)
        local h = if q.note then px(156) else px(132)
        local x = math.floor(VIEW.left + (vw - w) / 2)
        local y = math.floor(VIEW.top + (vh - h) / 2)
        draw.rect(VIEW.left, VIEW.top, vw, vh, tocolor(0, 0, 0, 0x40))
        draw.rect(x, y, w, h, tocolor(0x06, 0x17, 0x22, 0xD0))
        draw.rect(x, y, w, px(2), C.pale)
        border(x, y, w, h)
        local ts = fontSize(18)
        draw.text(string.upper(q.title), x + w / 2, y + px(16), C.title, { size = ts, align = "center" })
        draw.text(Format.clip(q.text, math.floor((w - px(40)) / textWidth("x", ROW_SIZE))), x + w / 2, y + px(48),
            C.pale, { size = ROW_SIZE, align = "center" })
        if q.note then
            draw.text(Format.clip(q.note, math.floor((w - px(40)) / textWidth("x", HINT_SIZE))), x + w / 2,
                y + px(76), C.teal, { size = HINT_SIZE, align = "center" })
        end
        local bw2, bh2, bgap = px(130), px(30), px(14)
        local by2 = y + h - px(46)
        local noX = math.floor(x + w / 2 - bgap / 2 - bw2)
        local yesX = math.floor(x + w / 2 + bgap / 2)
        for k = 1, 2 do
            local bx2 = if k == 1 then noX else yesX
            local isYes = k == 2
            local picked = (isYes and q.pick == 1) or (not isYes and q.pick == 2)
            local tint = if isYes then C.bad else C.pale
            if picked then
                draw.rect(bx2, by2, bw2, bh2, tint)
                glow(bx2, by2, bw2, bh2)
            end
            outline(bx2, by2, bw2, bh2, tint)
            draw.text(if isYes then q.yes else "CANCEL", bx2 + bw2 / 2, by2 + (bh2 - HINT_SIZE) / 2,
                if picked then C.ink else tint, { size = HINT_SIZE, align = "center" })
            self:addHit(bx2, by2, bw2, bh2, function(m)
                if isYes then
                    m:promptDone()
                else
                    m.prompt = nil
                end
            end, nil, function(m)
                if m.prompt == q then
                    q.pick = if isYes then 1 else 2
                end
            end)
        end
    elseif q then
        local w = px(560)
        local h = if q.kind == "confirm" then (if q.note then px(170) else px(150)) else px(150)
        local x = math.floor(VIEW.left + (vw - w) / 2)
        local y = math.floor(VIEW.top + (vh - h) / 2)
        draw.rect(VIEW.left, VIEW.top, vw, vh, tocolor(0, 0, 0, 0x60))
        draw.rect(x, y, w, h, C.ink)
        draw.rect(x, y, w, h, C.popup)
        draw.rect(x, y, w, px(3), C.pale)
        border(x, y, w, h)
        draw.text(string.upper(q.title), x + px(22), y + px(18), C.title, { size = fontSize(20) })
        local perChar = textWidth("x", ROW_SIZE)
        if q.kind == "confirm" then
            draw.text(Format.clip(q.text, math.floor((w - px(44)) / perChar)), x + px(22), y + px(58), C.white,
                { size = ROW_SIZE })
            if q.note then
                draw.text(Format.clip(q.note, math.floor((w - px(44)) / textWidth("x", HINT_SIZE))), x + px(22),
                    y + px(90), C.teal, { size = HINT_SIZE })
            end
        else
            local bx, by, bw, bh = x + px(22), y + px(56), w - px(44), px(38)
            draw.rect(bx, by, bw, bh, C.strip)
            outline(bx, by, bw, bh, C.pale)
            local ty = by + (bh - ROW_SIZE) / 2
            local shown = q.text
            if shown == "" then
                draw.text(q.default, bx + px(12), ty, C.dim, { size = ROW_SIZE })
            else
                shown = titleCase(shown)
                draw.text(shown, bx + px(12), ty, C.white, { size = ROW_SIZE })
            end
            if (now * 2) % 2 < 1.2 then
                draw.rect(bx + px(14) + textWidth(shown, ROW_SIZE), by + px(7), px(2), bh - px(14), C.pale)
            end
        end
        -- The buttons: SAVE / the yes button on the right, CANCEL left of it (a confirm box: left / right pick one).
        local bw2, bh2 = px(120), px(30)
        local okX, okY = x + w - px(22) - bw2, y + h - px(44)
        local cX = okX - px(12) - bw2
        local yesLabel = if q.kind == "confirm" then q.yes else "SAVE"
        local yesOn = q.kind ~= "confirm" or q.pick == 1
        local noOn = q.kind == "confirm" and q.pick == 2
        if q.kind == "confirm" then
            draw.rect(okX, okY, bw2, bh2, if yesOn then C.bad else C.strip)
            outline(okX, okY, bw2, bh2, C.bad)
            if yesOn then
                glow(okX, okY, bw2, bh2)
            end
        else
            draw.rect(okX, okY, bw2, bh2, C.pale)
        end
        draw.text(yesLabel, okX + bw2 / 2, okY + (bh2 - HINT_SIZE) / 2,
            if q.kind == "confirm" and not yesOn then C.bad else C.ink, { size = HINT_SIZE, align = "center" })
        self:addHit(okX, okY, bw2, bh2, function(m)
            m:promptDone()
        end, nil, function(m)
            if m.prompt == q and q.kind == "confirm" then
                q.pick = 1
            end
        end)
        draw.rect(cX, okY, bw2, bh2, if noOn then C.pale else C.strip)
        outline(cX, okY, bw2, bh2, C.pale)
        if noOn then
            glow(cX, okY, bw2, bh2)
        end
        draw.text("CANCEL", cX + bw2 / 2, okY + (bh2 - HINT_SIZE) / 2, if noOn then C.ink else C.pale,
            { size = HINT_SIZE, align = "center" })
        self:addHit(cX, okY, bw2, bh2, function(m)
            m.prompt = nil
        end, nil, function(m)
            if m.prompt == q and q.kind == "confirm" then
                q.pick = 2
            end
        end)
    end
end

-- A page's side list at SX, SW wide: `listY` its top, `sideH` its height (its title above it with `showTitle`).
function Menu:drawSide(frame, listY: number, sideH: number, mainFocused: boolean, showTitle: boolean, now: number)
    local side = frame.side
    local title = resolve(frame.page.side.title)
    if title and showTitle then
        draw.text(string.upper(title), SX + px(4), listY - px(26), if mainFocused then C.teal else C.title,
            { size = HEAD_SIZE })
    end
    -- A line under the rows for the list's footer (`side.footer(list)`: "12 / 186" and the like).
    local footer = if frame.page.side.footer then frame.page.side.footer(side) else nil
    -- The footer's line low in the panel; as many songs as fit above it, their rows evened out to fill the room
    -- right down to the line.
    local footH = if footer then px(20) else 0
    local lineY = listY + sideH - footH
    local searchH = if frame.page.side.search then px(40) else 0
    local tabsH = if side.tabs then px(38) else 0
    local room = lineY - (listY + px(8)) - searchH - tabsH - (if footer then px(2) else px(8))
    local baseH = if frame.page.side.rowH then px(frame.page.side.rowH) else ROW_H
    local sideRows = math.max(math.floor(room / baseH + 0.4), 3)
    local rowH = room / sideRows
    self:drawRows(side, SX, listY, SW, sideRows, not mainFocused, sideRows, sideH, rowH, searchH + tabsH)
    if tabsH > 0 then
        self:drawTabs(side, SX + px(16), listY + px(10), SW - px(32), px(28), not mainFocused, frame.page.side)
    end
    if searchH > 0 then
        -- The search box (the list's row 0): picked, it glows; typing, it shows a caret. Enter or a click starts
        -- typing.
        local bx, by, bw, bh = SX + px(16), listY + tabsH + px(10), SW - px(32), px(30)
        local picked = not mainFocused and side.cursor == 0
        local typing = picked and side.typing
        draw.rect(bx, by, bw, bh, if picked and not typing then C.tealGlow else C.strip)
        if picked then
            glow(bx, by, bw, bh)
        end
        local edge = if typing then C.pale elseif picked then C.teal else C.tealLine
        draw.rect(bx, by, bw, 1, edge)
        draw.rect(bx, by + bh - 1, bw, 1, edge)
        draw.rect(bx, by, 1, bh, edge)
        draw.rect(bx + bw - 1, by, 1, bh, edge)
        if picked then
            draw.rect(bx - px(10), by, px(4), bh, C.pale)
        end
        local q = side.query or ""
        local ty = by + (bh - ROW_SIZE) / 2
        local search = frame.page.side.search
        local shown = ""
        if q == "" and not typing then
            local hint = if type(search) == "string" then search else "Search"
            draw.text(hint, bx + px(12), ty, C.dim, { size = ROW_SIZE })
        else
            shown = Format.clip(q, math.max(math.floor((bw - px(30)) / textWidth("x", ROW_SIZE)), 4))
            draw.text(shown, bx + px(12), ty, C.white, { size = ROW_SIZE })
        end
        if typing and (now * 2) % 2 < 1.2 then
            draw.rect(bx + px(14) + textWidth(shown, ROW_SIZE), by + px(6), px(2), bh - px(12), C.pale)
        end
        self:addHit(bx, by, bw, bh, function(m)
            local page = m:current()
            if page and page.side then
                page.focus = "side"
                page.side.cursor, page.side.typing, page.side.free = 0, true, false
                m.editing = nil
            end
        end)
    end
    if footer then
        draw.rect(SX + px(20), lineY, SW - px(40), 1, C.tealLine)
        local fs = fontSize(12)
        draw.text(footer, SX + SW - px(24), lineY + (footH - fs) / 2, C.teal, { size = fs, align = "right" })
    end
end

-- A small chevron centred on cx, cy, `s` wide: a V pointing down, or up with `up`.
local function chevron(cx: number, cy: number, s: number, up: boolean, color: number)
    local t = math.max(px(3), 2)
    local n = math.max(math.floor(s / (t * 0.6)), 4)
    local h = s * 0.28 -- (its height: a wide, shallow arrow)
    local dir = if up then -1 else 1
    for k = 0, n do
        local f = k / n
        local dy = dir * ((1 - math.abs(2 * f - 1)) * h - h / 2)
        draw.rect(math.floor(cx - s / 2 + s * f - t / 2), math.floor(cy + dy - t / 2), t, t, color)
    end
end

-- The fold's arrow: this package's arrow_up / arrow_down textures (icons/*.png: smooth, sharp edges), centred on cx,
-- cy, `w` wide and half as tall; the drawn chevron when they can't be drawn.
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
    chevron(cx, cy, w * 0.6, up, color)
end

-- A list symbol (three dots, each with a line), in a box at x, y, `s` square.
local function listIcon(x: number, y: number, s: number, color: number)
    local t = math.max(math.floor(s / 7), 2)
    local gap = math.floor((s - 3 * t) / 2)
    for k = 0, 2 do
        local ly = y + k * (t + gap)
        draw.rect(x, ly, t, t, color)
        draw.rect(x + t * 2, ly, s - t * 2, t, color)
    end
end

-- Music apps: a pair of beamed notes, filling the same square as the list symbol with the same weight of line.
local function appsIcon(x: number, y: number, s: number, color: number)
    local t = math.max(math.floor(s / 7), 2)
    local hw = math.floor(s * 0.48) -- a head's width
    local hh = math.floor(s * 0.36) -- and height
    local lift = math.floor(s * 0.1) -- the right note sits a little higher
    local function head(hx: number, hy: number)
        local ok, drawn = pcall(function()
            return draw.image(hx, hy, hw, hh, getResourceName() .. ":texture/circle", color)
        end)
        if not ok or drawn == false then
            -- (no round image: a block with its corners off)
            draw.rect(hx + 1, hy, hw - 2, hh, color)
            draw.rect(hx, hy + 1, hw, hh - 2, color)
        end
    end
    local lx, ly = x, y + s - hh
    local rx, ry = x + s - hw, y + s - hh - lift
    head(lx, ly)
    head(rx, ry)
    -- the stems up from the heads' right sides, joined by a thick beam along the top
    local lsx, rsx = lx + hw - t, rx + hw - t
    local beam = math.floor(t * 1.5)
    draw.rect(lsx, y, t, ly + math.floor(hh / 2) - y, color)
    draw.rect(rsx, y, t, ry + math.floor(hh / 2) - y, color)
    draw.rect(lsx, y, rsx + t - lsx, beam, color)
end

-- A page with a drawer side list (`side.drawer`): the page (its card, then a fold's bar and the rows it opens) against
-- the window's right edge; its list to its left, tucked behind it until the tab sticking out of its top left corner
-- pulls it out (the tab goes along on the list's left edge); the strip and the key hints under the page.
function Menu:renderDrawer(frame, panelY: number, mainFocused: boolean, visible: number, now: number)
    -- The fold opens while its bar or its rows are picked, and shuts once the cursor goes back up to the card.
    if frame.foldAt and frame.focus == nil then
        local want = frame.cursor >= frame.foldAt
        if want ~= self:foldOpen() then
            self:setFold(want)
        end
    end
    local card = frame.page.card
    local out = anim(self.drawer, now)
    local opened = anim(self.fold, now)
    local ch = if card then px(card.height or 150) else 0
    local barH = if frame.foldAt then px(BAR_H) else 0
    local order = panelRows(frame)
    local foldRows = math.min(#order, visible)
    local foldFull = if foldRows > 0 then foldRows * ROW_H + px(16) else 0
    if not frame.foldAt then
        opened = 1 -- (no fold: the rows always show)
    end
    local foldH = math.floor(foldFull * opened + 0.5)
    local pageH = ch + barH + foldH
    -- The list is as tall as the page with its fold shut (the card and the bar), whatever the fold does.
    local fullH = if frame.foldAt then ch + barH else pageH

    -- The list, under the page: out, its right edge on the page's left edge; tucked away, behind the page.
    -- (a list wider than the page tucks away with its extra width kept off the page's right edge)
    local listX = math.floor(X - SW * out - math.max(SW - W, 0) * (1 - out) + 0.5)
    if out > 0.001 then
        SX = listX
        -- Its title once there's room for it beside the page's own.
        local title = resolve(frame.page.side.title) or ""
        local room = X - listX - px(12) - textWidth(string.upper(title), HEAD_SIZE)
        self:drawSide(frame, panelY, fullH, frame.focus ~= "side", room > 0, now)
    end

    -- The tab, on the list's left edge at the page's top (on the page's own left edge with the list away).
    local tw, th = px(TAB_W), px(TAB_H)
    local tx = listX - tw
    local drawers = frame.page.drawers or { frame.page.side }
    for i, spec in ipairs(drawers) do
        -- (several: one under the other, a small gap between; the one shown is the open drawer's, the lit one the
        -- keys are on)
        local ty = panelY + (i - 1) * (th + px(6))
        local opening = self:drawerOut() and (i == (self.drawerAt or 1) or not frame.page.drawers)
        local onTab = frame.focus == "tab" and (i == (self.tabAt or 1) or not frame.page.drawers)
        -- (`active`: the drawer the player's sound comes from now, marked until that changes)
        local active = false
        if spec.active then
            local ok, v = pcall(spec.active)
            active = ok and v == true
        end
        draw.rect(tx, ty, tw, th, C.ink)
        draw.rect(tx, ty, tw, th, if onTab then C.pale elseif opening or active then C.tealGlow else C.panel)
        if active then
            draw.rect(tx, ty, px(3), th, if onTab then C.ink else C.teal)
        end
        self:topLine(tx, ty, tw, opening or onTab or active)
        border(tx, ty, tw + 1, th) -- (its right edge under the list's or the page's)
        local is = math.floor(tw * 0.48)
        local ix, iy = tx + math.floor((tw - is) / 2), ty + math.floor((th - is) / 2) + px(2)
        local ic = if onTab then C.ink elseif opening or active then C.white else C.pale
        if spec.icon == "apps" then
            appsIcon(ix, iy, is, ic)
        else
            listIcon(ix, iy, is, ic)
        end
        self:addHit(tx, ty, tw, th, function(m)
            if m:drawerOut() and (i == (m.drawerAt or 1) or not frame.page.drawers) then
                m:setDrawer(false)
            else
                m:openTab(i) -- (out, on its search box)
            end
        end, nil, function() end)
    end

    -- The page, opaque so the list behind it doesn't show through (and takes the clicks over it).
    draw.rect(X, panelY, W, pageH, C.ink)
    self:addHit(X, panelY, W, pageH, function() end, function() end, function() end)
    local y = panelY
    -- The rows under the card (and its fold's bar), coming down as the fold opens: drawn before the card, so what
    -- the card draws past its bottom (a button's glow) shows over them, not under.
    if foldH > 0 then
        local ry = panelY + ch + barH
        local fit = math.floor((foldH - px(16)) / ROW_H + 0.001)
        if fit >= 1 then
            local still = foldH < foldFull
            self.noBorder = true -- (the page's border goes round it)
            self:drawRows(frame, X, ry, W, math.min(fit, foldRows), mainFocused, math.min(fit, foldRows), foldH,
                nil, nil, still)
            self.noBorder = false
        else
            draw.rect(X, ry, W, foldH, C.panel)
        end
    end
    if card then
        draw.rect(X, y, W, ch, C.panel)
        -- (the settings bar's ground and its line drawn first, as part of the card's window: what the card draws past
        -- its bottom (a button's glow) shows over them, not under)
        if frame.foldAt then
            draw.rect(X, y + ch, W, barH, C.panel)
            draw.rect(X + px(20), y + ch, W - px(40), 1, C.tealLine)
        end
        -- (lit while the keys are anywhere in the player's window: its card, the settings bar or the settings)
        self:topLine(X, y, W, mainFocused)
        local ok, err = pcall(card.draw, {
            x = X, y = y, w = W, h = ch, px = px, size = fontSize, colors = C, menu = self,
            selected = if mainFocused then self:selected() else nil, cap = cap, textWidth = textWidth,
            hit = function(hx, hy, hw, hh, run, wheel, hover, drag)
                self:addHit(hx, hy, hw, hh, run, wheel, hover, drag)
            end,
        })
        if not ok then
            draw.text(Format.clip(tostring(err), 80), X + px(20), y + px(20), C.bad or C.white, { size = HINT_SIZE })
        end
        y += ch
    end

    -- The fold's bar: its name, and a chevron for which way it goes.
    if frame.foldAt then
        local item = frame.items[frame.foldAt]
        local picked = mainFocused and frame.cursor == frame.foldAt
        if not card then
            draw.rect(X, y, W, barH, C.panel)
            draw.rect(X + px(20), y, W - px(40), 1, C.tealLine)
        end
        if picked then
            glow(X + px(6), y + px(3), W - px(12), barH - px(6))
        end
        local color = if picked then C.white else C.teal
        -- A wide arrow in the bar's middle: up while the fold is shut, down while it's open (its name is in the
        -- rows it opens).
        arrow(X + W / 2, y + barH / 2, px(44), not self:foldOpen(), color)
        local at = frame.foldAt
        local function pick(m)
            local page = m:current()
            if page then
                page.focus = nil
                page.cursor = at
                m.editing = nil
            end
        end
        self:addHit(X, y, W, barH, pick, nil, pick)
        y += barH
    end

    -- The page's border: round the card, the bar and the rows the fold opened, as one window.
    border(X, panelY, W, pageH)

    -- The strip and the hints under the page; the menu centred by its tallest (the fold open).
    local sy = panelY + pageH + px(6)
    self:drawStrip(X, sy, W, 90, now)
    self:drawHints(sy + DESC_H + px(14), W)
    self.tall = panelY + ch + barH + foldFull + px(6) + DESC_H + px(14) + HINT_H * HINT_MOST - Y
    -- (the window's middle with its fold shut, from the title's top: the window is centred by it)
    self.centerAt = panelY - Y + (if frame.foldAt then (ch + barH) / 2 else pageH / 2)
end

function Menu:render()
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
    if not closing then
        self:repeatHeld(now)
        self:dragNow(now)
        self:hover()
    else
        self.dragging = nil
    end
    self.hits = {}
    lastLit = nil -- (the highlight drawn last this frame: a choice made before the next pulses it)
    lastLitSwitch = false
    frame = self:current()
    if not frame then
        return
    end
    local split = frame.side ~= nil
    local drawer = isDrawer(frame)
    local spec = frame.page.side
    layout(split, drawer, frame.page.width, spec and spec.width, spec and spec.left)
    if drawer and frame.focus == "side" and not self:drawerOut() then
        -- (pointed at while it was tucking away)
        self:focus("main")
    end
    -- Centred top to bottom in the window, by how tall this page drew last frame (its description strip counted at
    -- its tallest, so the menu doesn't shift as the description changes).
    Y = math.floor(VIEW.top + math.max((VIEW.bottom - VIEW.top - (self.tall or px(FULL_H))) / 2, px(MARGIN / SCALE)))
    if drawer and self.centerAt then
        -- A drawer page: its window (the card and the settings bar, the settings shut) in the middle of the screen,
        -- top to bottom (the settings open downward from there).
        Y = math.floor(VIEW.top + (VIEW.bottom - VIEW.top) / 2 - self.centerAt)
        Y = math.max(Y, math.floor(VIEW.top + px(MARGIN / SCALE)))
    end
    local shown = self:slide(now)
    local backdrop = if self.isOpen and self.handoff then 1 elseif not self.isOpen and self.handedOff then 0 else shown
    -- Slid from its left-most edge (a drawer's list and tab, or a side list left of the page), so all of it goes off
    -- the window's right edge on the way out, and comes in from there.
    local leftEdge = X
    if drawer then
        leftEdge = X - SW * anim(self.drawer, now) - px(TAB_W)
    elseif split then
        leftEdge = math.min(X, SX)
    end
    local dx = math.floor((1 - shown) * (VIEW.right - leftEdge) + 0.5)
    X += dx
    SX += dx
    if not closing and frame.page.update then
        pcall(frame.page.update, self, now)
    end
    local card = frame.page.card
    local cardRows = if card then math.ceil(((card.height or 150) + 8) / 34) else 0
    local visible = math.max(VISIBLE - cardRows, 4)
    -- The rows the panel shows (a card's own rows are drawn in the card, not here).
    local own = 0
    for _, it in ipairs(frame.items) do
        if not it.inCard then
            own += 1
        end
    end
    local rows = math.min(own, visible)
    local sideLeft = split and frame.page.side.left == true
    local fullW = if split and not sideLeft then SX + SW - X else W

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
    local topY = Y + px(48)
    if sub then
        draw.text(Format.clip(sub, 90), X + px(2), Y + px(42), C.teal, { size = SUB_SIZE })
        topY = Y + px(70)
    end
    local panelY = topY
    local mainFocused = frame.focus == nil
    -- The window being used (the card, the rows, or the side list) shows a bright line along its top.
    local sel = if mainFocused then self:selected() else nil
    self.lit = if frame.focus == "tab" then "tab"
        elseif not mainFocused then frame.side
        elseif card and sel and sel.inCard then "card"
        elseif sel and sel.kind == "fold" then "fold"
        else frame
    if drawer then
        self:renderDrawer(frame, panelY, mainFocused, visible, now)
        self:drawOverlays(now)
        return
    end

    -- The page's card (a player, a summary...), above the rows.
    if card then
        local ch = px(card.height or 150)
        draw.rect(X, panelY, W, ch, C.panel)
        self:topLine(X, panelY, W, self.lit == "card")
        border(X, panelY, W, ch)
        local ok, err = pcall(card.draw, {
            x = X, y = panelY, w = W, h = ch, px = px, size = fontSize, colors = C, menu = self,
            selected = if mainFocused then self:selected() else nil, cap = cap, textWidth = textWidth,
            hit = function(hx, hy, hw, hh, run, wheel, hover, drag)
                self:addHit(hx, hy, hw, hh, run, wheel, hover, drag)
            end,
        })
        if not ok then
            draw.text(Format.clip(tostring(err), 80), X + px(20), panelY + px(20), C.bad or C.white, { size = HINT_SIZE })
        end
        panelY += ch + px(8)
    end

    -- The page's rows, and its side list beside them as tall as the card and the rows together.
    -- (a side list may ask for more height than the rows take: `side.height`; the page's panel stretches to match)
    local minH = if split and frame.page.side.height then px(frame.page.side.height) - (panelY - topY) else 0
    local natural = rows * ROW_H + px(16)
    local panelH = self:drawRows(frame, X, panelY, W, visible, mainFocused, rows,
        if minH > natural then minH else nil)
    local bottom = panelY + panelH
    if split then
        -- Exactly as tall as the card and the rows beside it: from the card's top to the rows' bottom.
        self:drawSide(frame, topY, bottom - topY, mainFocused, true, now)
    end

    -- Description / status strip, and the key hints.
    local sy = bottom + px(6)
    if sideLeft then
        self:drawStrip(SX, sy, X + W - SX, 150, now)
    else
        self:drawStrip(X, sy, fullW, if split then 150 else 90, now)
    end
    -- Key hints.
    self:drawHints(sy + DESC_H + px(14), fullW, if sideLeft then X + W - SX else nil)
    self.tall = sy + DESC_H + px(14) + HINT_H * HINT_MOST - Y
    self:drawOverlays(now)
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
        elseif other.order < order or (other.order == order and who < getResourceName()) then
            slot += 1
            table.insert(before, other)
        else
            after += 1
            table.insert(beyond, other)
        end
    end
    layout(false)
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
    pcall(triggerEvent, SHORTCUT_SHOWN, root, getResourceName(), order, wide)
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
    local other = self.overlay ~= nil and self.overlay ~= getResourceName()
    local a = if other then 0.35 else 1
    if other and drawOnTop and os.clock() - (self.overlayAt or 0) >= SLIDE_IN then
        pcall(drawOnTop)
    end
    local function fade(r: number, g: number, b: number, alpha: number): number
        return tocolor(r, g, b, math.floor(alpha * a + 0.5))
    end
    draw.rect(x, y, w, rowH, fade(0x06, 0x17, 0x22, 0xC8))
    -- (a thin light-blue border round it, as the main menu's tiles)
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

return Menu
