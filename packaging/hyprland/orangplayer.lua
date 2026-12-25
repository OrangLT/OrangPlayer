-- needs Hyprland 0.55 or newer
-- save as ~/.config/hypr/orangplayer.lua, add require("orangplayer") to hyprland.lua

local function player(command)
    return hl.dsp.exec_cmd("orangplayer " .. command)
end

local mod = "SUPER + ALT + "

hl.bind(mod .. "P", player("play-pause"), { locked = true, description = "Play or pause" })
hl.bind(mod .. "Right", player("next"), { locked = true, description = "Next song" })
hl.bind(mod .. "Left", player("previous"), { locked = true, description = "Previous song" })
hl.bind(mod .. "period", player("seek +10"), { locked = true, repeating = true, description = "Forward 10 seconds" })
hl.bind(mod .. "comma", player("seek -10"), { locked = true, repeating = true, description = "Back 10 seconds" })
hl.bind(mod .. "Up", player("volume +5"), { locked = true, repeating = true, description = "Volume up" })
hl.bind(mod .. "Down", player("volume -5"), { locked = true, repeating = true, description = "Volume down" })
hl.bind(mod .. "L", player("like"), { description = "Like this song" })
hl.bind(mod .. "O", player("toggle"), { description = "Show or hide the player" })
hl.bind(mod .. "M", player("mini"), { description = "Mini player" })
hl.bind(mod .. "V", player("pip"), { description = "Picture in picture" })
hl.bind(mod .. "F", player("search"), { description = "Search for music" })

-- the player floats its small windows itself, this keeps them clear
hl.window_rule({
    name = "orangplayer-small",
    match = { class = "^orangplayer$", title = "^OrangPlayer (mini|video)$" },
    no_blur = true,
    no_dim = true,
    opacity = "1.0 override 1.0 override",
})
hl.window_rule({
    name = "orangplayer-video",
    match = { class = "^orangplayer$", title = "^OrangPlayer video$" },
    keep_aspect_ratio = true,
})

-- media keys, only when nothing else in your config has them
-- hl.bind("XF86AudioPlay", player("play-pause"), { locked = true })
-- hl.bind("XF86AudioNext", player("next"), { locked = true })
-- hl.bind("XF86AudioPrev", player("previous"), { locked = true })
