# Tier list: every gun at its best setup

`index.html` is the tier list: every gun in the live game, plus the conversions and variant barrels / trigger groups
that make a gun into a different one, each with the attachment setup that gets it the most kills per life. It's one
static file (the data is inside it), so it works opened straight from disk or on any static host. The page itself
explains how the score works, how the tiers are cut, how sure each ranking is, and what it doesn't count. Every gun's
best setup is on the page (the *Best setups table* view, each gun's panel, a CSV download) and in `setups.csv`.

Game data: the live game's, as in `data/` when the run was made (15 November 2026 export).

## Files

| File | What it is |
| --- | --- |
| `../../crates/recoilsim-core/examples/tierlist.rs` `variants` | Picks what gets scored: every non-test gun, plus each attachment that turns it into a different gun (`write_variants` has the rule). Writes `variants.json`. |
| `variants.json` | The 489 entries: 276 guns and 213 conversions / variants. |
| `../../crates/recoilsim-core/examples/tierlist.rs` | The scoring model and the search (the Rust engine, on every core). |
| `search.json` | Each entry's best setup and its numbers (the slow step's output). |
| `analyse.py` | Tiers, roles and the robustness numbers; writes `index.html` from `page.html`, and `setups.csv`. |
| `setups.csv` | Every entry's best setup, by class and gun name (conversions after their gun). |
| `page.html` | The page, without its data. |

## Running it again (after a data update, or a change to the model)

```
cargo run -p recoilsim-core --release --example tierlist -- variants docs/tierlist/variants.json
cargo run -p recoilsim-core --release --example tierlist -- search docs/tierlist/variants.json docs/tierlist/search.json
cargo run -p recoilsim-core --release --example tierlist -- rescore docs/tierlist/search.json rescore.json
python docs/tierlist/analyse.py docs/tierlist/search.json rescore.json
```

On 12 cores: `variants` about 7 seconds, `search` about an hour (it runs twice: the second time against
everyone's best setups from the first), `rescore` about 17 minutes (every alternative model), `analyse.py` under a
minute. `rescore.json` isn't kept in git: it only takes the 17 minutes.

To try a change to the model without the hour-long search, score the setups already found:
`MODEL="flick_a=1.2,react=0.15" cargo run ... -- quick docs/tierlist/search.json out.json` (`MODEL` takes any
setting below by name, and also changes `rescore`'s base and every alternative built on it; `rescore` takes
`ONLY_MODELS=base,aimwide` to run only some alternatives). To search a few
guns again against everyone else, `ONLY="M4,MG36" cargo run ... -- try docs/tierlist/search.json
docs/tierlist/variants.json out.json`: the setups in `search.json` make the field, the named guns (game names) are
searched again, and every row is scored. (`ONLY` with `search` searches only those guns, against a field of only
those guns.) `probe <weapon> "<slot>=<attachment>;..." <studs> data [mode]` prints a gun's average climb,
the pull-down and the scatter shot by shot.

## The model's numbers

All in `BASE_MODEL` in `tierlist.rs`; `rescore` changes them (`comp70`, `aimwide`, `cover0`, ...). The score is the
expected kills per life (fights strung together until you lose one): 45 % pushing, 30 % holding an angle, 25 % a
stream of enemies.

The human settings (how well recoil is held down, burst timing, mobility, sprint-to-fire, how often fights are
streams) can't be measured from the game files, so they were calibrated against the community's read of the game:
the IAR36 (.300 BLK.) as the best all-rounder, the M4 burst strong but janky for most players (low S), and the
SPEAR LT too hard to control for most. Every one of them is also scored at other values (the alternatives), and each
gun's panel shows how its rank moves.

| Setting | Value | Meaning |
| --- | --- | --- |
| `aim_y` | 0.25 studs | aim height above the torso's centre (the upper chest: a shot a little high is a headshot) |
| `comp`, `comp_sd`, `tau` | 0.95, 0.05, 0.05 s | share of the average recoil climb held down, its spread fight to fight, and the hand's ramp-up from the first shot |
| `ads_frac` | 0.5 | share of aim time added to a pushing fight (about half start already aimed) |
| `aim` | 2.0 | scales all the aim errors below (a real player on a strafing target) |
| `flick_s`, `flick_a`, `settle` | 1.0 studs, 1.5°, 0.15 s | aim error at the start of a fight (× `aim`), and how fast it settles |
| `strafe`, `steady` | 0.4 studs, 0.08° | aim error on every shot (× `aim`; moving target, unsteadiness) |
| `off_s`, `off_a` | 0.25 studs, 0.08° | an offset that lasts a whole fight (× `aim`) |
| `zoom_k` | 0.4 | angles × (1.5 / zoom)^k, studs × (zoom / 1.5)^k: magnification steadies far, hurts close |
| `drop_err`, `lead_err`, `target_v` | 0.15, 0.35, 12 studs/s | per-fight error holding over for drop / leading a strafing target |
| `click_rpm`, `tap_rpm` | 360, 300 | fastest a semi-automatic is clicked (and never before the last shot's kick has settled to a quarter of its peak); automatics tapped from 40 studs out |
| `burst_n`, `burst_gap` | 4, 0.15 | automatics' short bursts from 60 studs out: rounds per pull, pause (s) between pulls |
| `burst_late` | 0.06 | how late (s) each next burst comes after the cooldown allows it (burst guns are janky to time) |
| `head_y` | 1.5 | where a gun that kills with one headshot aims when going for the head (studs above the torso's centre); 0 turns it off |
| `wait` | 0.15 s | a semi / bolt shooter may wait this long for a steadier first shot |
| `overshoot` | 0.15 s | a held automatic keeps firing this long past a kill (a switch keeps spraying: into the next enemy if they're right there, else the magazine empties before a reload) |
| `mob` | 0.04 s | head start per stud/s of walking speed over 14 (pushing) |
| `max_pull` | 15 °/s | fastest the aim can be dragged down and stay on target (0: no limit) |
| `sprint_frac` | 0.5 | share of pushes that start from a sprint (adds the game's sprint-to-fire time, `unsprintspeed`, read like `aimspeed`) |
| `human_sd` | 0.08 s | timing luck in who shoots first |
| `retarget` | 0.2 s | turning to an enemy straight after a kill |
| `hold_w`, `react`, `hold_flick` | 0.3, 0.1 s, 0.5 | holding an angle: weight, the enemy's lateness, the flick's size |
| `imm_push`, `imm_hold` | 0.3, 0.5 | chance the next enemy comes straight after a kill |
| `gap_min`, `gap_mean` | 1.5 s, 4 s | otherwise a gap of `gap_min` + an exponential (half when holding); reload if there's time |
| `stream_w`, `imm_stream`, `stream_gap` | 0.25, 0.6, 1.2 s | a stream of enemies: weight, chance the next comes straight away, else a gap of 0.3 s + an exponential |
| `free`, `free_t` | 0.45, 0.7 s | chance a fresh enemy hasn't seen you, and how late they start |
| `pair`, `pair_lag` | 0.25, 0.3 s | chance (of the rest) a second enemy comes at once, and how late they start shooting |
| `cover`, `walls`, `cover_edge` | 0.25, `WALLS`, 0.8 | share of fights through penetrable walls, the penetration they need (0.5 / 1.0 / 1.2 / 1.5 / 2.0 / 3.0 at 15 / 20 / 35 / 10 / 15 / 5 %), and the win chance when only one side gets through |
| `stealth` | 0.06 s | suppressed (an attachment, or built in): head start in each fight after the first (no radar ping) |
| `spare_s` | 0.3 s | mean fire spent between fights (an exponential), out of the magazine before any reload |
| distances | 10-300 studs | weights 8, 17, 18, 17, 13, 11, 8, 5, 3 % |

An enemy gun that can't kill at a distance (a median over 4 s) isn't in the field there.
