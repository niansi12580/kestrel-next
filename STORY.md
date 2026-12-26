# Kestrel-Next | F10 story tools

[简体中文](STORY.zh-CN.md) · Windows desktop, offline story only, Xbox Series 1.0.2.1.

## Play normally

1. Start **`start-kestrel-next.cmd`**. Choose your game folder on first use. Play and use the tools on the same save in `data/`. No second launcher or restart is needed.
2. When you can control your character, close the game's pause menu and open **F10 → Cheats**. Left-click Category for the next group or right-click for the previous one. On the keyboard, press Enter, adjust with the arrow keys and press Enter to accept or Esc to cancel.
3. Click or press Enter to toggle or run an action. For actions marked **Confirm**, click or press Enter a second time within three seconds. **Reset all cheats** stops active effects. It does not undo items, money, travel or progress already saved.

### Your first change in a session

- All effects start off, including extra aim assist. Browsing, changing a selection, marking a position, resetting or clicking a grant just once does not create a backup.
- The first actual effect, including aim from Controls, waits for a verified copy of the latest **on-disk** saves and local game storage. Save in-game first to include recent progress. The F10 status changes from **Backing up** to **Save backed up**. Ordinary toggles and resets reuse this copy. Confirmed training changes get their own checkpoints.
- If there is no committed save yet, save in-game and retry. If copying or checking fails, the request is not applied. Check disk space, write permissions and `logs/play-*.log`. Changing scenes or resetting while waiting can cancel a request.
- To restore, **exit the game**. Keep a copy of your current `data/7952987A/`. Pick a completed timestamped folder in `save-backups/` with a `BLAKE3SUMS.txt` receipt. Move the current `saves/` and `storage/` aside and copy both from that backup's `7952987A/` into `data/7952987A/`. Do not merge versions. Leave `settings.ini` and custom controls alone. Ignore unfinished `.partial` folders.

### Upgrading from separate profiles

The launcher keeps using `data/`. It never guesses which playthrough is newer or overwrites the old `story-data/`. If you want to continue a separate playthrough instead, exit first, back up both folders, then use the restore steps above with `story-data/7952987A/` as the source. The old `01-Story.cmd` is no longer needed.

## Extra aim assist (experimental)

Open **Cheats → Category → 2/9 Aim assist**. Strength is also available under Quick access and Controls. Hold right mouse or LT in the aiming view on foot. Only visible, unobstructed human NPCs fighting the player are eligible. It does not fire for you. Release aim, make a large manual turn, switch away or open the menu to stop correction.

- Stock adds nothing. **+25% to +300%** in 25-point steps controls the *additional* tracking gain, not a multiplier on the game's own assist or a change to mouse sensitivity.
- Gentle (+50%), Balanced (+100%), Strong (+200%) and Maximum (+300%) adjust gain, cone, range and turn rate. Try Balanced first. Narrow the cone if it follows a nearby enemy instead. Height, target preference and input source are separate.
- Check **Assisted frames** after an encounter. **Reset aim assist** restores stock behavior.

## Player training

Manually save in offline free play. Open **F10 → Cheats → 3/9 Player → Training & limits**, or right-click Category once from Quick access to reach **9/9 Player · Training**. Wait for the current lead and three levels. An unavailable or ambiguous record is never changed.

- **Max all three** raises strength, cardio and focus to regular level 4 for this lead only. Confirm again within three seconds. Existing special strength level 5 is preserved. Switch leads to edit the other character.
- **Apply selected levels** changes only selected skills (Keep or 1–4), including decreases. A changed level starts with zero points and workouts. Each regular strength or cardio step adds or removes 10 from the respective health or stamina maximum rank. Strength also affects muscle appearance; save and reload to refresh it.
- **Max focus capacity** independently raises the capacity rank to 100 without lowering higher values. This is not a refill or Unlimited focus. The footer shows maximum ranks, not current charges.
- **Prevent level loss** keeps a session floor and follows higher levels without freezing progress. Press again or reset to disable it. Switching leads, death, reload or a failed edit releases it.
- **Undo last training edit** works on the same unchanged training state and releases the lock. It is not a cross-session restore. A new verified on-disk save backup precedes each manual change, enabling the floor, or undo. No repeated backup on automatic maintenance. Keep F10 open while backing up.
- If you see **Rejected; restored**, the edit was rolled back. Wait until you can move freely, check the displayed levels and try again. Check the Fitness app if a secondary stat was unavailable. If verification requires a backup check, exit without saving and see the recovery steps above. Look for `training: current levels ready` and `training: verified current character` in the play log. Save normally in-game after verifying the result.

## Categories

| Group | Examples |
| --- | --- |
| 1 Quick access | Aim, protection, healing, ammo, stamina, focus, wanted level, repairs and cash |
| 2 Aim assist | Presets, strength, cone, range, turn rate, height, preference and input |
| 3 Player | Training shortcut, regeneration, speed, jump, fall protection and invisibility |
| 4 Wanted & AI | Clear or set stars, disable pursuit, change police or pedestrian reactions |
| 5 Vehicle | Repair, auto repair, protection, power, boost, stop, flip, tires and jump. Auto repair pauses while you use the phone and checks for new damage or flat tires when you put it away. Use manual repair or wash for cosmetic issues. |
| 6 World | Weather, time, speed, gravity, night vision, clear screen filter, lightning, traffic and crowds |
| 7 Gear & garage | Cash, 91 weapon/item choices, 98 vehicle choices, wash and doors. The game may reject unavailable selections. |
| 8 Travel | Launch, five session slots, undo last move, unstuck and confirmed ground at a nearby loaded waypoint (up to 90 m) |
| 9 Player · Training | Levels, maximum ranks, focus capacity, level floor and one-step undo |

## Night vision and screen color

- **F10 → Cheats → 6/9 World → Night vision**. Turning it off or resetting cheats releases the requested preset. An identified replacement scene filter is left alone.
- Still tinted? Use **Clear screen filter** directly below it. Confirm again within 3 seconds. This turns night vision off and removes the current screen preset once, including a scene filter, without resetting other cheats, picture settings or frame generation.

## Troubleshooting

- On desktop, the supported game and Bink versions use synchronous video decoding by default. Movies still play, but CPU time can rise during playback. Use `start-kestrel-next.cmd -NativeVideo` for the original scheduling for one launch, keeping the same save and settings. VR always keeps native scheduling.

- The supported desktop launcher validates the packaged ViceHook 0.15.0 SDK at startup. VR, Doctor and new benchmark launches do not use the story tools. Run `start-kestrel-next.cmd -NoStoryTools` to skip the SDK without switching saves.
- Extra DLL/ASI mods in the normal mod locations take precedence. Missing or altered components, unexpected files in `story-tools/` and unsupported builds disable the tools rather than blocking normal play. Keep the packaged SDK and its own logs separate from other mods.
- `start-kestrel-next.cmd -DryRun` checks binding and eligible SDK exports without starting gameplay, loading the SDK or taking a backup. Check `logs/play-*.log` for `story: SDK script ready`, `story: gameplay ready` or `story: verified pre-effect save backup`. See [third-party notices](THIRD-PARTY-NOTICES.md) and [licenses](licenses/vicehook/).
