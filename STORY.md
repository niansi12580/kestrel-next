# Kestrel-Next | F10 story tools

[简体中文](STORY.zh-CN.md) · Windows desktop, offline story only, Xbox Series 1.0.2.1.

## Play normally

1. Start **`start-kestrel-next.cmd`** for Windows Native or **`start-kestrel-classic.cmd`** for Classic. Both desktop launchers include the tools; you do not have to switch profiles or restart to use them.
2. When you can control your character, close the game's pause menu and open **F10 → Cheats**. Left-click Category for the next group or right-click for the previous one. On the keyboard, press Enter, adjust with the arrow keys and press Enter to accept or Esc to cancel.
3. Click or press Enter to toggle or run an action. For actions marked **Confirm**, click or press Enter a second time within three seconds. **Reset all cheats** stops active effects. It does not undo items, money, travel or progress already saved.

### Your first change in a session

- All effects start off, including extra aim assist. Browsing, changing a selection, marking a position, resetting or clicking a grant just once does not create a backup.
- The first actual effect, including aim from Controls, waits for a verified copy of the latest **on-disk** saves and local game storage. Save in-game first to include recent progress. The F10 status changes from **Backing up** to **Save backed up**. Ordinary toggles and resets reuse this copy. Confirmed training changes get their own checkpoints.
- If there is no committed save yet, save in-game and retry. If copying or checking fails, the request is not applied. Check disk space, write permissions and the corresponding log below. Changing scenes or resetting while waiting can cancel a request.
- To restore, **exit the game** and choose the correct row below. Back up that progress folder first. Pick a complete timestamped backup with a `BLAKE3SUMS.txt` receipt; ignore `.partial` directories. Move the current `saves/` and `storage/` aside, then copy both from the backup’s `7952987A/` to the matching progress folder. Do not merge different versions. Leave `settings.ini` and custom bindings alone.

### Upgrading from separate profiles

| Desktop launcher | Progress | Backups | Logs |
| --- | --- | --- | --- |
| Native (default) | `native/data/7952987A/` | `native/save-backups/` | `native/logs/*-Desktop-play.log` |
| Classic | `data/7952987A/` | `save-backups/` | `logs/play-*.log` |

Each Native profile copies and checks `saves/` and `storage/` from this installation’s `data/7952987A/` only if the destination title directory does not yet exist. Native VR uses `native/vr-data/` without story tools. The three saves progress independently. Legacy `story-data/` is not imported automatically. To restore it, exit, back up both folders and follow the steps above.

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

- Native validates `native/story-tools/` and only enables the bundled ViceHook 0.15.0 SDK. For missing or changed components, extract a fresh ZIP or run `start-kestrel-next.cmd -NoStoryTools` to skip the SDK on the same Native desktop save. VR, Doctor and benchmark launches exclude the tools.
- On first use `-DryRun` checks the release, GPU and game build. `-PrepareOnly` prepares local files and checks 79 menu entries and 14 SDK exports without playing, loading the SDK or triggering a tool backup. Later dry runs also check the prepared profile. These offscreen checks are not in-game acceptance.
- Classic retains the original mod priority and synchronous video compatibility settings. Use `start-kestrel-classic.cmd -NativeVideo` for one launch with the original video scheduling, or `-NoStoryTools` to opt out of tools.
- Look for `story: SDK script ready`, `story: gameplay ready` and `story: verified pre-effect save backup` in the corresponding log. See [third-party notices](THIRD-PARTY-NOTICES.md) and [licenses](licenses/vicehook/).
