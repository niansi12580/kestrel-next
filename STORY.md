# Kestrel-Next | F10 story tools

[简体中文](STORY.zh-CN.md) · Offline story only, Xbox Series 1.0.2.1. Use the normal launcher for regular saves, VR and benchmarks. It does not load the optional SDK.

## Start a separate playthrough

1. Run **`start-kestrel-next.cmd`**, choose the game folder and exit the game. Then double-click **`01-Story.cmd`**. On first use it copies available progress, settings and controls from the normal profile into **`story-data/`**. If there are no saves yet, it starts fresh. There is no sync back to `data/`.
2. Once you can control your character, close the game's pause menu and open **F10 → Cheats**. Left-click **Category** for the next group or right-click for the previous one. With a keyboard, press Enter, use the arrows, then Enter to accept or Esc to cancel.
3. Click a toggle or action, or press Enter. Confirm cash and item grants a second time within three seconds. Check the status below the list. Every category has **Reset all cheats**.

Tools and extra aim settings start off every session. A reset stops ongoing effects; it does **not** undo a grant, move or mission already saved to the separate profile. Exit and run the normal launcher to resume your normal playthrough.

## Extra aim assist (experimental)

Open **Cheats → Category → 2/8 Aim assist**. Strength is also available under Quick access and Controls. Hold right mouse or LT in the aiming view on foot. Only visible, unobstructed human NPCs fighting the player are eligible. It does not fire for you. Release aim, make a large manual turn, switch away or open the menu to stop correction.

- Stock adds nothing. **+25% to +300%** in 25-point steps controls the *additional* tracking gain, not a multiplier on the game's own assist or a change to mouse sensitivity.
- Gentle (+50%), Balanced (+100%), Strong (+200%) and Maximum (+300%) adjust gain, cone, range and turn rate. Try Balanced first. Narrow the cone if it follows a nearby enemy instead. Height, target preference and input source are separate.
- Check **Assisted frames** after an encounter. **Reset aim assist** restores stock behavior.

## Categories

| Group | Examples |
| --- | --- |
| 1 Quick access | Aim, protection, healing, ammo, stamina, focus, wanted level, repairs and cash |
| 2 Aim assist | Presets, strength, cone, range, turn rate, height, preference and input |
| 3 Player | Regeneration, speed, jump, fall protection and invisibility |
| 4 Wanted & AI | Clear or set stars, disable pursuit, change police or pedestrian reactions |
| 5 Vehicle | Repair, protection, power, boost, stop, flip, tires and jump |
| 6 World | Weather, time, speed, gravity, night vision, lightning, traffic and crowds |
| 7 Gear & garage | Cash, 91 weapon/item choices, 98 vehicle choices, wash and doors. The game may reject unavailable selections. |
| 8 Travel | Five session slots, undo last move, unstuck and confirmed ground at a nearby loaded waypoint (up to 90 m) |

## Updating and troubleshooting

- Exit first. Back up `data/`, `story-data/` and custom input files. If moving folders, keep the complete story folder including the hidden marker. Do not merge saves, run two instances or overwrite another SDK installation.
- Excavator: W/S drive, A/D steer, Shift/Ctrl operate the arm, Q closes the claw. Shift alone does not accelerate.
- Both profiles share the render cache. No GPU, upscaler, frame generation or swap-buffer mode is forced by the story shortcut.
- `01-Story.cmd -DryRun` checks binding and the SDK without starting gameplay or creating the save copy. See `logs/play-*.log`, `logs/stdout-*.log` and `story-tools/ViceHook.log`. Search for `story: SDK script ready`, `story: gameplay ready` and `story: extra aim totals`.
- The story launcher disables other mods. Keep `story-tools/` free of extra files. It checks the unmodified ViceHook 0.15.0 DLL and its configuration before use. See [third-party notices](THIRD-PARTY-NOTICES.md) and [licenses](licenses/vicehook/).
