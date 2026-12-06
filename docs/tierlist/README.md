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
| `variants.py` | Picks what gets scored: every non-test gun, plus each attachment that turns it into a different gun (its docstring has the rule). Writes `variants.json`. |
| `variants.json` | The 489 entries: 276 guns and 213 conversions / variants. |
| `../../crates/recoilsim-core/examples/tierlist.rs` | The scoring model and the search (the Rust engine, on every core). |
| `search.json` | Each entry's best setup and its numbers (the slow step's output). |
| `analyse.py` | Tiers, roles and the robustness numbers; writes `index.html` from `page.html`, and `setups.csv`. |
| `setups.csv` | Every entry's best setup, by class and gun name (conversions after their gun). |
| `page.html` | The page, without its data. |

## Running it again (after a data update, or a change to the model)

```
python docs/tierlist/variants.py
cargo run -p recoilsim-core --release --example tierlist -- search docs/tierlist/variants.json docs/tierlist/search.json
cargo run -p recoilsim-core --release --example tierlist -- rescore docs/tierlist/search.json rescore.json
python docs/tierlist/analyse.py docs/tierlist/search.json rescore.json
```

On 12 cores: `variants.py` about 1.5 minutes, `search` about an hour (it runs twice: the second time against
everyone's best setups from the first), `rescore` about 8 minutes (every alternative model), `analyse.py` under a
minute. `rescore.json` isn't kept in git: it only takes the 8 minutes.

To try a change to the model without the hour-long search, score the setups already found:
`MODEL="flick_a=1.2,react=0.15" cargo run ... -- quick docs/tierlist/search.json out.json` (`MODEL` takes any
setting below by name; `rescore` takes `ONLY_MODELS=base,aim2x` to run only some alternatives). To try a few guns
first, set `ONLY` to their names (`ONLY="M4,AK12" cargo run ... search ...`); the field they're scored against is
then only those guns. `probe <weapon> "<slot>=<attachment>;..." <studs> data [mode]` prints a gun's average climb,
the pull-down and the scatter shot by shot.

## The model's numbers

All in `BASE_MODEL` in `tierlist.rs`; `rescore` changes them (`comp70`, `aim2x`, `hold`, ...). The score is the
expected kills per life (fights strung together until you lose one), 60 % pushing and 40 % holding an angle.

| Setting | Value | Meaning |
| --- | --- | --- |
| `comp`, `tau` | 0.85, 0.08 s | share of the average recoil climb pulled down, and how far the hand lags behind it |
| `ads_frac` | 0.5 | share of aim time added to a pushing fight (about half start already aimed) |
| `flick_s`, `flick_a`, `settle` | 1.0 studs, 1.5°, 0.15 s | aim error at the start of a fight, and how fast it settles |
| `strafe`, `steady` | 0.4 studs, 0.08° | aim error on every shot (moving target, unsteadiness) |
| `off_s`, `off_a` | 0.25 studs, 0.08° | an offset that lasts a whole fight |
| `zoom_k` | 0.4 | angles × (1.5 / zoom)^k, studs × (zoom / 1.5)^k: magnification steadies far, hurts close |
| `drop_err`, `lead_err`, `target_v` | 0.15, 0.35, 12 studs/s | per-fight error holding over for drop / leading a strafing target |
| `click_rpm`, `tap_rpm` | 480, 300 | fastest a semi-automatic is clicked; automatics tapped from 40 studs out |
| `wait` | 0.15 s | a semi / bolt shooter may wait this long for a steadier first shot |
| `overshoot` | 0.15 s | a held automatic keeps firing this long past a kill |
| `mob` | 0.01 s | head start per stud/s of walking speed over 14 (pushing) |
| `human_sd` | 0.08 s | timing luck in who shoots first |
| `retarget` | 0.2 s | turning to an enemy straight after a kill |
| `hold_w`, `react`, `hold_flick` | 0.4, 0.1 s, 0.5 | holding an angle: weight, the enemy's lateness, the flick's size |
| `imm_push`, `imm_hold` | 0.3, 0.5 | chance the next enemy comes straight after a kill |
| `gap_min`, `gap_mean` | 1.5 s, 4 s | otherwise a gap of `gap_min` + an exponential (half when holding); reload if there's time |
| distances | 10-300 studs | weights 8, 17, 18, 17, 13, 11, 8, 5, 3 % |

An enemy gun that can't kill at a distance (a median over 4 s) isn't in the field there.
