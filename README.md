# GDLVL Solver / Trace Lab — v0.3

Экспериментальный офлайн-сольвер Geometry Dash на Rust с нативным окном egui/eframe, без Electron. Не подключается к игровому процессу и не управляет игрой.

## Запуск (Windows 11)

1. Установить Rust stable с https://rustup.rs/ и при необходимости Visual Studio Build Tools с компонентом Desktop development with C++.
2. Распаковать архив. Открыть PowerShell в папке с Cargo.toml.
3. `cargo test --all-targets` — проверка тестов; `cargo run --release` — окно. Можно запустить `run.bat`.
4. `cargo build --release` — исполняемый файл `target/release/gdlvl-solver.exe`.

## Как пользоваться

- Run — запуск поиска; Pause — остановка; Step — один физический тик; Reset — очистка.
- Встроенный уровень доступен сразу. Вставить строку GD или перетащить текстовый файл. Поддерживаются открытая строка и base64 + gzip/zlib. Контейнеры .gmd/.plist/.gmd2 и загрузка по ID не реализованы.
- Голубые трейсы — текущие ветви, красные — погибшие, зелёный — путь после повторной симуляции, жёлтые точки — моменты прыжков.
- Камера следует за поиском; перетаскивание и колесо мыши позволяют перемещаться и масштабировать. Fit level — обзор уровня.
- Play verified model route — воспроизведение найденного пути по физическим тикам. Export solution.csv — координаты и события прыжка (tick обозначает состояние до действия). Экспорт только после успешной повторной симуляции.
- Beam width — лимит одновременно живых состояний. Ticks/frame — верхний лимит расчёта на кадр. Параметры физики доступны для калибровки и сбрасывают поиск при изменении.

## Архитектура

`src/lib.rs`: декодер, парсер, индекс по X, фиксированный шаг 240 Гц, AABB для куба, SAT для треугольников, посадка на блоки, поиск с ограниченным фронтом и объединением одинаковых состояний, повторная симуляция.

`src/main.rs`: интерфейс, визуализация, управление поиском и воспроизведением. Поиск выполняется в отдельном потоке (`src/worker.rs`) с мягким бюджетом 10 мс на пачку. UI получает ограниченный снимок фронта, а не весь фронт. Rayon параллелит ветви при наличии не менее 256 состояний; упорядоченная сборка результатов сохраняет детерминизм. Пауза завершает текущую пачку, Step выполняет один тик, Reset заменяет worker. Это не гарантия 60 FPS. Трейсы ограничены последними 180 точками, 48 погибшими ветвями, 32 видимыми живыми ветвями; итоговый путь хранится отдельно. Фронт и количество тиков ограничены. История прыжков разделяется через Arc до изменения.

## Ограничения

- Только приближённая физика обычного Cube при постоянной скорости и нормальной гравитации. 240 Гц — выбранная частота модели, не заявление о побитовой идентичности GD. Параметры приблизительные. Нет сверки с игровым клиентом.
- Поддерживаются стандартные блоки ID 1–7 и базовый шип ID 8. Остальные ID отображаются маркерами, но не участвуют в коллизиях; поэтому результат для таких уровней заведомо неполный. Не реализованы орбы, пады, порталы, триггеры, движущиеся объекты, удержание прыжка, смены режимов и многие расширенные свойства объектов.
- Уровень считается завершённым через 180 единиц после самого правого объекта, а не по реальному игровому end trigger.
- Beam search не гарантирует обнаружение всех возможных решений. Исчерпание фронта означает отсутствие пути среди рассмотренных состояний, а не доказательство невозможности.
- Проверка исходников не заменяет сборку. В среде подготовки архива не было cargo/rustc и доступа к загрузке компилятора. Rust-тесты и GUI не запускались. Добавлен Windows CI для проверки и сборки на GitHub.

## Справка по формату

- https://github.com/gd-programming/gd.docs/blob/main/docs/resources/client/level-components/inner-level-string.md
- https://github.com/gd-programming/gd.docs/blob/main/docs/topics/levelstring_encoding_decoding.md
- https://flowvix.github.io/gd-info-explorer/ids

## Изменения v0.2

- Вычислительный поток отделён от UI, обмен через ограниченные каналы.
- Параллельное вычисление ветвей, детерминированное объединение.
- Коллизия с верхом блока проверяется в момент пересечения высоты, а не только в конце тика.
- Проверка входных таймингов replay, тесты фонового worker и детерминизма. Точная физика игрового клиента ещё не подтверждена.

## Live Forecast (v0.3)

Experimental Cube-only telemetry mode. Load the matching level, click **Listen on localhost :39771**. Local UDP packets use `AGD1,session,tick,x,y,vy,grounded` (ASCII, one observation per datagram, monotonically increasing session ID and tick, grounded 0/1). Coordinates and velocity use the model's units; tick rate is 240 Hz. Session IDs must increase on restart. The UI coalesces samples and re-anchors up to 10 times/s. Latest-job-wins worker, rolling 60–1200 tick horizon, quantized dedupe (actual states unchanged), bounded snapshots. Gray traces are stale. A horizon is not a solved level. This is a local read-only interface, not a completed Geode integration or game-verified route. Run `python examples/live_demo.py` with the built-in demo level to exercise synthetic telemetry; the sender intentionally does not read or control GD.

Architecture reference: [gdsolver/gdsolver](https://github.com/gdsolver/gdsolver/tree/cbf5010b5a039d5335823153168fa9ae39f4f982) (MIT), particularly docs/ARCHITECTURE.md. Independently implemented Rust forecast; no upstream code copied. Actual Geode telemetry, measured physics, press/release, and game-verified repair loop are pending.

## Auto Bot / local TAS (v0.4)

Click **Start bot** on a supported Cube level to drive the local simulator at a nominal 240 Hz. The controller requests a rolling 480–1200 tick prediction on a background worker; each chosen input plan is independently replayed from its absolute anchor before adoption. At each tick it checks position, velocity, grounding and session. A divergent or exhausted plan never produces a blind click; the simulator waits and requests a new anchor. The purple line is the driven path, green the selected future plan, cyan the candidates, red collisions. Waiting suspends simulation time, so continuous wall-clock real-time performance is not claimed. Unsupported objects and settings prevent arming. New tests cover absolute tick actions, collision rejection, divergence, and a closed-loop single-spike level. This does not yet inject inputs into Geometry Dash; a Geode adapter with a real game verifier and progress suppression remains required.

## Geode bridge v0.5 (experimental)

Windows, GD 2.2091, Geode 6. Build via the Geode bridge Actions workflow. Install the `.geode` artifact in `geode/mods`, launch a custom level in practice mode, then click **Connect Geode / load exported level** in the Rust application. The mod exports the current serialized level to `%TEMP%/autogdbot-level.txt`. Rust accepts only matching AGD2 level fingerprints and returns AGT1 binary trace packets (loopback UDP 39771/39772). Cyan traces are model candidates; orange indicates incomplete geometry. Old session/anchor packets are discarded and the overlay expires. No injected inputs or record changes. Reload/connect for a new level. The bridge samples `processCommands` calls and estimates vertical speed from position differences at nominal 240 Hz; tick alignment, coordinates, physics calibration, and actual overlay appearance require a real GD test. Normal mode and unsupported active modes are excluded. Official level export is not yet supported when its string is absent. Reference: gdsolver/gdsolver architecture, independently implemented bridge.
