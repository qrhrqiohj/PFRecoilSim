# Tier list: every gun at its best setup

`index.html` is the tier list: every gun in the live game, plus the conversions and variant barrels / trigger groups
that make a gun into a different one, each with the attachment setup that wins it the most fights. It's one static
file (the data is inside it), so it works opened straight from disk or on any static host. The page itself explains
how the score works, how the tiers are cut, how sure each ranking is, and what it doesn't count.

Game data: the live game's, as in `data/` when the run was made (15 November 2026 export).

## Files

| File | What it is |
| --- | --- |
| `variants.py` | Picks what gets scored: every non-test gun, plus each attachment that turns it into a different gun (its docstring has the rule). Writes `variants.json`. |
| `variants.json` | The 489 entries: 276 guns and 213 conversions / variants. |
| `../../crates/recoilsim-core/examples/tierlist.rs` | The scoring model and the search (the Rust engine, on every core). |
| `search.json` | Each entry's best setup and its numbers (the slow step's output). |
| `analyse.py` | Tiers, roles and the robustness numbers; writes `index.html` from `page.html`. |
| `page.html` | The page, without its data. |

## Running it again (after a data update, or a change to the model)

```
python docs/tierlist/variants.py
cargo run -p recoilsim-core --release --example tierlist -- search docs/tierlist/variants.json docs/tierlist/search.json
cargo run -p recoilsim-core --release --example tierlist -- rescore docs/tierlist/search.json rescore.json
python docs/tierlist/analyse.py docs/tierlist/search.json rescore.json
```

On 12 cores: `variants.py` about 1.5 minutes, `search` about 25 minutes, `rescore` about 3 minutes (16 versions of
the model), `analyse.py` under a minute. `rescore.json` (about 2 MB) isn't kept in git: it only takes the 3 minutes.
To try a few guns first, set `ONLY` to their names (`ONLY="M4,AK12" cargo run ...`); the field they're scored
against is then only those guns.

## The model's numbers

All in `BASE_MODEL` in `tierlist.rs`; `rescore` changes each one in turn (`comp50`, `aim2x`, ...):

| Setting | Value | Meaning |
| --- | --- | --- |
| `comp` | 0.75 | share of the average recoil climb the player pulls down |
| `ads_frac` | 0.5 | share of aim time added to each fight (about half start already aimed) |
| `human_sd` | 0.08 s | timing luck in who shoots first |
| `retarget` | 0.15 s | turning to a second enemy |
| `second_w` | 0.3 | how much the second fight counts |
| `click_rpm` | 480 | fastest a semi-automatic is clicked |
| `tap_rpm` | 300 | automatics tapped from 40 studs out |
| `flick_s`, `flick_a`, `settle` | 0.8 studs, 0.6°, 0.2 s | aim error at the start of a fight, and how fast it settles |
| `strafe`, `steady` | 0.3 studs, 0.08° | aim error on every shot (moving target, unsteadiness) |
| `off_s`, `off_a` | 0.25 studs, 0.08° | an offset that lasts a whole fight |
| `wait` | 0.15 s | a semi / bolt shooter may wait this long for a steadier first shot |
| `mob` | 0.01 s | head start per stud/s of walking speed over 14 |
| distances | 10-300 studs | weights 8, 17, 18, 17, 13, 11, 8, 5, 3 % |
