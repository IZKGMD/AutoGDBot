# AutoGDBot Native v0.7.3 — Stereo Madness milestone 1

Install one .geode on Windows GD 2.2091 / Geode 6. In the mod settings enable **Auto-jump (experimental TAS)**, then enter normal or practice mode. Default is trace-only. This stage targets the opening normal-speed cube section, NOT a completed Stereo Madness clear.

- One main trace with gold press markers. Draw only when aligned with observed player.
- Tick-indexed plan, checks x/y/vertical delta/ground state before each press; stale and divergent routes cannot drive. One-tick jump pulses, released on next tick or reset/exit.
- Stop prediction before unmodeled gameplay objects. Known cosmetic color controls ignored.
- Normal-speed model starts from documented reference values 1.29825044 px/tick, raw jump 11.180 and gravity 0.216, with provisional 0.25 conversion to position delta. Actual tick phase, collision boxes and calibration remain unverified in-game.
- Calibration CSV in Windows temporary directory: autogdbot-stereo-trace.csv. Contains pre-step tick, hook dt, x/y, raw game velocity, measured delta-y, grounded, issued jump and drift count. No external process, no network.
- The model uses approximate static AABB geometry. No ship, portals, pads, or full-level proof. Normal and practice modes both support traces and opt-in automated input. Normal mode may record progress; automated runs must not be presented as legitimate completions.

## Acceptance sequence
1. Flat floor: measured tick spacing and jump arc vs observed game.
2. Opening Stereo Madness cube obstacles: repeatable automatic press/release, no death, aligned trace.
3. Ship and portals: measured transitions and continuous control.
4. Full Stereo Madness practice run from start to finish, without checkpoints or human input, verified in actual GD. A successful CI is not evidence of this.

Reference: https://github.com/gdsolver/gdsolver/blob/main/dp/src/dp/speed.hpp (numerical reference only; independent implementation).

### First-spike regression
The 0.7.2 recording showed a collision at 1.90% and a late jump on attempt 2. v0.7.3 adds a conservative approach margin, standard spike envelope, clearance ordering, protection against postponed committed jumps, more frequent recovery requests and position-aligned rendering. These margins are provisional for the opening single spike, not a proof of triple-spike clearance. Calibration data remains required.
