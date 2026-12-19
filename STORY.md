# Kestrel-Next | F10 story tools

[简体中文](STORY.zh-CN.md) · Windows desktop, offline story only, Xbox Series 1.0.2.1.

## Play normally

1. Start **`start-kestrel-next.cmd`**. Choose your game folder on first use. Play and use the tools on the same save in `data/`. No second launcher or restart is needed.
2. When you can control your character, close the game's pause menu and open **F10 → Cheats**. Left-click Category for the next group or right-click for the previous one. On the keyboard, press Enter, adjust with the arrow keys and press Enter to accept or Esc to cancel.
3. Click or press Enter to toggle or run an action. Confirm cash and item grants twice within three seconds. **Reset all cheats** stops active effects. It does not undo items, money, travel or progress already saved.

### Your first change in a session

- All effects start off, including extra aim assist. Browsing, changing a selection, marking a position, resetting or clicking a grant just once does not create a backup.
- The first actual effect, including aim from Controls, waits for a verified copy of the latest **on-disk** saves and local game storage. Save in-game first to include recent progress. The F10 status changes from **Backing up** to **Save backed up**. No extra copy is made on another toggle or reset that session.
- If there is no committed save yet, save in-game and retry. If copying or checking fails, the request is not applied. Check disk space, write permissions and `logs/play-*.log`. Changing scenes or resetting while waiting can cancel a request.
- To restore, **exit the game**. Keep a copy of your current `data/7952987A/`. Pick a completed timestamped folder in `save-backups/` with a `BLAKE3SUMS.txt` receipt. Move the current `saves/` and `storage/` aside and copy both from that backup's `7952987A/` into `data/7952987A/`. Do not merge versions. Leave `settings.ini` and custom controls alone. Ignore unfinished `.partial` folders.

### Upgrading from separate profiles

The launcher keeps using `data/`. It never guesses which playthrough is newer or overwrites the old `story-data/`. If you want to continue a separate playthrough instead, exit first, back up both folders, then use the restore steps above with `story-data/7952987A/` as the source. The old `01-Story.cmd` is no longer needed.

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

## Troubleshooting

- The supported desktop launcher validates the packaged ViceHook 0.15.0 SDK at startup. VR, Doctor and new benchmark launches do not use the story tools. Run `start-kestrel-next.cmd -NoStoryTools` to skip the SDK without switching saves.
- Extra DLL/ASI mods in the normal mod locations take precedence. Missing or altered components, unexpected files in `story-tools/` and unsupported builds disable the tools rather than blocking normal play. Keep the packaged SDK and its own logs separate from other mods.
- `start-kestrel-next.cmd -DryRun` checks binding and eligible SDK exports without starting gameplay, loading the SDK or taking a backup. Check `logs/play-*.log` for `story: SDK script ready`, `story: gameplay ready` or `story: verified pre-effect save backup`. See [third-party notices](THIRD-PARTY-NOTICES.md) and [licenses](licenses/vicehook/).
