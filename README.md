# AutoGDBot Native v0.7.6 — Stereo Madness milestone 1

Install one .geode on Windows GD 2.2091 / Geode 6. In the mod settings enable **Auto-jump (experimental TAS)**, then enter normal or practice mode. Default is trace-only. This stage targets the opening normal-speed cube section, NOT a completed Stereo Madness clear.

- One main trace with gold press markers. Draw only when aligned with observed player.
- Tick-indexed plan, checks x/y/vertical delta/ground state before each press; stale and divergent routes cannot drive. One-tick jump pulses, released on next tick or reset/exit.
- Stop prediction before unmodeled gameplay objects. Known cosmetic color controls ignored.
- Normal-speed model starts from documented reference values 1.29825044 px/tick, raw jump 11.180 and gravity 0.216, with measured 0.225 conversion to position delta and gravity applied on the first jump tick. Actual tick phase, collision boxes and calibration remain unverified in-game.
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

### Measured calibration (v0.7.4)
User-provided CSV: two identical attempts, 391 samples each. Input at tick 382, x=495.931, first airborne sample tick 383. Raw 10.964 becomes delta-y 2.4669; each subsequent sample falls by 0.0486. All eight airborne samples have raw velocity times 0.225. Original prediction 2.795 on the first tick exceeded observed velocity by 0.3281 and triggered divergence immediately. New core regression checks all eight y and vy values. Diagnostic CSV now consistently records pre-input state; stable normal-speed dx is retained rather than re-estimated from rounded coordinate differences. Descending/landing/ship behavior still needs actual game samples.

### Platform milestone (v0.7.5)
The v0.7.4 video reaches 6.46% of Stereo Madness, four jumps, drift 0 at 6.00%, drift 1 at 6.29%. The forecast lands near the trailing edge of the second platform. A minimum 7-unit overlap at landing is a provisional conservative model change, not measured engine geometry. Invalid old plans are cleared before testing new ones; up to 16 candidate paths can be checked against the real player (only one displayed). Diagnostic CSV includes expected state and plan bounds. Tests cover a near-edge landing and alternative-route recovery; the real platform section still needs a game run.

### Proactive planning (v0.7.6)
Target horizon 720 ticks (3 s at 240 Hz), subject to 60 ms worker budget and known-mechanics boundaries. On a committed route, preserve the next 96 ticks and start the next search from the predicted endpoint. Stitch only exact matching endpoints and accept only candidates compatible with the observed live state. Allow one job to finish instead of canceling it every 12 ticks; filter collision geometry once per shared X coordinate, reducing per-state scans. HUD `ahead` counts future-anchor requests, not successful extensions. Unit tests cover long horizons, exact prefix joins, and distant geometry filtering. In-game throughput and passage beyond 6.46% are not yet measured.
