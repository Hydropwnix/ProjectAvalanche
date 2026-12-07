-- Small text helpers shared by the menu and its sections.
local Format = {}

-- 1234567 -> "1,234,567"
function Format.number(n: number?): string
    if n == nil then
        return "--"
    end
    local whole = math.floor(n + 0.5)
    local negative = whole < 0
    local digits = tostring(math.abs(whole))
    local out = digits:reverse():gsub("(%d%d%d)", "%1,"):reverse()
    if out:sub(1, 1) == "," then
        out = out:sub(2)
    end
    return if negative then "-" .. out else out
end

-- 1500000 -> "1.5M", 100000 -> "100K" (for short labels)
function Format.short(n: number): string
    local function trim(x: number): string
        local s = string.format("%.1f", x)
        return (s:gsub("%.0$", ""))
    end
    if n >= 1000000 then
        return trim(n / 1000000) .. "M"
    elseif n >= 1000 then
        return trim(n / 1000) .. "K"
    end
    return tostring(math.floor(n))
end

-- "elise" -> "Elise", "big_mac" -> "Big Mac", "PSYMON" stays "PSYMON"
function Format.title(s: string): string
    local spaced = s:gsub("_", " ")
    return (spaced:gsub("(%a)(%w*)", function(first, rest)
        return first:upper() .. rest
    end))
end

-- Cuts a string to at most `max` bytes (draw.text takes at most 256), never inside a character: text in other
-- languages takes 2 to 4 bytes a character (UTF-8), and half a character would be refused.
function Format.clip(s: string, max: number): string
    if #s <= max then
        return s
    end
    local cut = math.max(max - 3, 0)
    -- Back to the start of the character the cut lands in (its continuation bytes are 0x80 to 0xBF).
    while cut > 0 do
        local b = string.byte(s, cut + 1)
        if b == nil or b < 0x80 or b >= 0xC0 then
            break
        end
        cut -= 1
    end
    return s:sub(1, cut) .. "..."
end

return Format
