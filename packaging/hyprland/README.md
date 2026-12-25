# OrangPlayer on Hyprland

Needs Hyprland 0.55 or newer, which reads its config from `hyprland.lua`.

## Keys and rules

```
cp /usr/share/orangplayer/hyprland/orangplayer.lua ~/.config/hypr/
echo 'require("orangplayer")' >> ~/.config/hypr/hyprland.lua
```

In the player, Settings has a "Copy Hyprland setup" button with the same text.

| Keys | What they do |
| --- | --- |
| Super Alt P | play or pause |
| Super Alt Left, Right | previous, next |
| Super Alt comma, period | back, forward 10 seconds |
| Super Alt Up, Down | volume |
| Super Alt L | like |
| Super Alt O | show or hide |
| Super Alt M | mini player |
| Super Alt V | picture in picture |
| Super Alt F | search |

The mini player and picture in picture float in the corner on every workspace. Drag them anywhere, they remember the place until the player closes. Hiding moves the player to the special workspace `orangplayer` and the music goes on.

In a group the player leaves the group first, so the other windows stay. In a small tile it shows only the cover or the video with a few buttons.

For your own rules the class is always `orangplayer`. The titles are `OrangPlayer mini`, `OrangPlayer video`, or the song followed by `OrangPlayer`. Rules like `float` and `size` only look at a window when it opens.

Media keys work through `playerctl`. The player also offers its actions to Hyprland as global shortcuts, `hyprctl globalshortcuts` lists them:

```lua
hl.bind("SUPER + P", hl.dsp.global("orangplayer:play-pause"))
```

## Waybar

Copy `waybar.jsonc` to `~/.config/waybar/orangplayer.jsonc`, include it as its first lines show, and add `waybar.css` to your `style.css`.

## Commands

`orangplayer help` lists them all. For scripts:

```
orangplayer status --format json
orangplayer status --format '{artist} {title}' --follow
```

## Colors

"Use desktop colors" in Settings follows `~/.cache/wal/colors.json` from pywal, `~/.config/hypr/colors.conf` or `colors.lua` from matugen, or the active border color of Hyprland. It updates when they change.
