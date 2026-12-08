--[[
    A slide switch for the on / off rows, square cornered: a box track with a square knob that slides across when
    the value changes (on: a filled green track, the knob at the right, a soft green glow round it; off: a dark
    track, the knob at the left; both edged light blue).
]]

local Switch = {}

-- How long the knob takes to slide across (seconds).
local SLIDE = 0.12

-- The glow round a switch that's on (`icons/switch_glow.png`, white, tinted): its colour, and how far it reaches past
-- the track each way (of the track's height; the picture is the track's 3.5 by 2.5 heights); it fades in and out as
-- the knob slides. Without the picture, soft rings drawn round the track instead.
local GLOW_RGB = { 0x80, 0xFF, 0xC8 }
local GLOW_REACH = 0.75
local glowImage = true

local slides: { [string]: { t: number, at: number } } = {}

-- A box's outline, `t` wide.
local function outline(x: number, y: number, w: number, h: number, t: number, color: number)
    draw.rect(x, y, w, t, color)
    draw.rect(x, y + h - t, w, t, color)
    draw.rect(x, y + t, t, h - t * 2, color)
    draw.rect(x + w - t, y + t, t, h - t * 2, color)
end

-- Draws the switch with its right edge at `right`, centred on `cy`, `h` tall (twice as wide). `key` names the row,
-- so its knob slides when the value changes. `colors`: on, offFill, offLine, knobOn, knobOff. Returns the width.
function Switch.draw(key: string, right: number, cy: number, h: number, on: boolean, colors): number
    local now = os.clock()
    local target = if on then 1 else 0
    local s = slides[key]
    if s == nil then
        s = { t = target, at = now }
        slides[key] = s
    end
    local step = math.max(now - s.at, 0) / SLIDE
    s.at = now
    if s.t < target then
        s.t = math.min(target, s.t + step)
    elseif s.t > target then
        s.t = math.max(target, s.t - step)
    end
    h = math.max(math.floor(h + 0.5), 8)
    local w = h * 2
    local x, y = math.floor(right - w + 0.5), math.floor(cy - h / 2 + 0.5)
    local pad = math.max(math.floor(h * 0.15 + 0.5), 2)
    local d = h - pad * 2
    local edge = math.max(math.floor(h * 0.08 + 0.5), 1)
    if s.t > 0 and not colors.noGlow then
        local a = math.floor(255 * s.t + 0.5)
        local r = h * GLOW_REACH
        local drawn = glowImage and pcall(function()
            if draw.image(x - r, y - r, w + r * 2, h + r * 2, getResourceName() .. ":texture/switch_glow",
                tocolor(GLOW_RGB[1], GLOW_RGB[2], GLOW_RGB[3], a)) == false then
                error("no glow picture")
            end
        end)
        if not drawn then
            glowImage = false
            local reach = math.max(math.floor(r * 0.6 + 0.5), 3)
            for i = reach, 1, -1 do
                local fall = 1 - (i - 0.5) / reach
                outline(x - i, y - i, w + i * 2, h + i * 2, 1,
                    tocolor(GLOW_RGB[1], GLOW_RGB[2], GLOW_RGB[3], math.floor(120 * fall * fall * s.t + 0.5)))
            end
        end
    end
    draw.rect(x, y, w, h, if on then colors.on else colors.offFill)
    -- (the light blue edge round it, on and off)
    outline(x, y, w, h, edge, colors.offLine)
    local kx = math.floor(x + pad + s.t * (w - d - pad * 2) + 0.5)
    if on then
        -- (on: the black knob bigger, out to the edge's inside (dark on the bright track it looks smaller), from
        -- the same middle)
        local grow = math.max(pad - edge, 0)
        draw.rect(kx - grow, y + pad - grow, d + grow * 2, d + grow * 2, colors.knobOn)
    else
        draw.rect(kx, y + pad, d, d, colors.knobOff)
    end
    return w
end

return Switch
