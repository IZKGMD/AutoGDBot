# AutoGDBot Native v0.6

One Geode mod, C++ only. No external EXE, UDP, separate window, or modified game executable. Install the Windows artifact from Actions in geode/mods (replaces v0.5 bridge by retaining its mod ID). GD 2.2091 and Geode 6. Enter a level in practice mode; predicted paths and a diagnostic label appear in the game.

## Implementation
- Actual loaded GameObject rectangles sampled on game thread; decorations omitted.
- Background bounded reachability search, 240 nominal ticks, beam width 192, soft 30 ms budget per forecast. Every 24 observed calls a new local snapshot replaces stale work.
- Quantized dedupe with exact surviving state, parent-linked paths, eight displayed alternatives.
- Cube normal gravity/full size only. Approximate AABB hazards and static geometry; ignores trigger effects and mechanics not yet implemented. Orange = incomplete local model; green = preferred model candidate, not an actual verified solution.
- No automatic input in this build. Actual game calibration, full modes, trigger simulation and safe local TAS controller remain to implement.
- Core tests run separately from the Windows Geode build. In-game visual behavior requires actual client testing.

Rust prototype remains in Git history. Reference: https://github.com/gdsolver/gdsolver (architecture only; independently written code).
