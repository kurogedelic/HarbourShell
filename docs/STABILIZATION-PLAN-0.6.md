# Harbour 0.6: Stabilization, portability and appearance

**Status:** implementation plan, 2026-12-22. The version number is a planning target, not a release announcement.

Harbour should become a durable, small computing environment rather than a collection of retro-styled apps. The same applications, documents, interaction conventions and drawing APIs should work on the Cardputer Zero, other small Linux computers, desktop hosts and the browser. The hardware actually connected to a host determines which functions are available, not which built-in apps exist.

This is a stabilization project, not a rewrite. The current Rust renderer, bitmap fonts, widgets, shell, file operations and stack player are the starting points. New app development should be secondary until the acceptance criteria below are met.

## 1. Baseline and scope

- Public main at the time of this plan: `22b87f53221f94b8b61d36be5c6a77d9ade1489d`.
- The current desk-menu, Graph and HarbourStack work is in [feat/desk-menus-stack-graph](https://github.com/kurogedelic/HarbourShell/tree/feat/desk-menus-stack-graph) (`8b0167c9b863be3f5399a136ebb53b8ec05bf76d`). Review and reconcile this branch before implementation. Do not accidentally mix unrelated source changes into the plan PR.
- The code review underlying this plan is static; the visual discrepancies and runtime findings still need reproduction and regression tests.
- Keep the device's existing 320 × 170 logical display working, with larger/resizable desktops where appropriate. Preserve the existing file formats, settings and application identities.
- A long-term goal is for the public runtime specification, sample documents and conformance tests to make independent implementations possible, without dependence on a particular IDE or hardware model.
- This plan does not commit to a release date, a complete HyperCard implementation, full third-party console compatibility, a new physical machine, or replacement of existing working apps.

## 2. Stage 0 — Protect documents and establish a baseline

### P0: prevent loss of unsaved work

In the desk file-open path, the host can raise an existing app instance and invoke `open_path()` directly. Paint, Sheet and Graph hold their own unsaved document states; Text Editor has a separate host-side confirmation flow. An external Open/Open With request must be equivalent to an app's own Open command.

- [ ] Add a shared, cancellable document lifecycle/replace request to the app contract: Open, New, Close, Quit and Reload. A pending request continues only after Save or Don't Save.
- [ ] Save failure, Save As cancellation and cancellation of the unsaved dialog must preserve the old document, selection, undo state and window. Opening a malformed or unsupported document must not replace the active one.
- [ ] Route Files, desk file icons, Open With, Edit in Paint, import/export and app-menu operations through the same lifecycle; check keyboard Quit, window close, background-window close and host shutdown.
- [ ] Define per-document versus per-app window identity explicitly. Keep single-instance behavior initially, but never silently replace a document. Allow more than one document window later only if the lifecycle supports it.
- [ ] Register file associations once, by app ID, extension and optional signature, including `.graph`, `.hstack` and supported legacy stack files. Avoid hardcoded Open With lists. Distinguish installed apps from a compiled registry entry and check capability requirements.
- [ ] Mark destructive operations and enforce confirmations consistently; use atomic writes where feasible and report errors.

Relevant code: `src/bin/harbour-shell.rs`, `src/launcher/app.rs`, `src/launcher/fileops.rs`, `src/launcher/apps/files.rs`, `paint.rs`, `sheet.rs`, `graph/mod.rs`, `src/text_editor.rs`.

### Reproduce and record the baseline

- [ ] Run native unit/integration tests and headless tests; record exact commit and target.
- [ ] Capture all built-in apps at 320 × 170 and larger desk sizes, including menus and modal dialogs, in English and Japanese.
- [ ] Save reference screenshots in a deliberate test-fixture workflow; use the existing `tools/golden.sh` and scripted headless runner instead of maintaining screenshots manually. Include HarbourStack and the new desk menus.
- [ ] Record existing design exceptions rather than immediately rewriting the whole UI.

## 3. Stage 1 — One application model

Consolidate the existing `Screen` special cases and `LauncherApp` interface into a single app lifecycle wherever practical. Migrate Calculator, Clock, Text Editor, Terminal and Settings incrementally; Home/desktop and OS-level overlays remain host-owned. Preserve their stable IDs, help, menus, settings and existing keyboard behavior during migration.

- [ ] Centralize application metadata: stable ID, display names, icons, file associations, supported actions, initial/minimum size, resize policy, input declarations, and per-function capability requirements.
- [ ] Built-in app registration, installed package catalog, Home, Settings > Apps and Files/Open With must use consistent information. Keep user Show/Hide and folder order independent of platform capability.
- [ ] Use a common command descriptor for app menus, File/Edit/View/Actions headings, keyboard shortcuts, context actions, enabled/disabled/checked state and execution. Do not guess a menu's heading from a string command ID.
- [ ] Standardize dirty-state reporting, help, dialogs, focus, lifetime, background ticks, resource cleanup and app-level error feedback.
- [ ] Remove Snake from the standard shipped Home catalog (retain existing code as an optional test/example for now, not a permanent second app architecture). Do not delete user data.
- [ ] Keep Yacht experimental until it is ready; give it the same UI and capability contracts before shipping it generally.
- [ ] HarbourStack is a standard built-in on supported targets; share the same package identity across native and web builds.

### App repair checklist

| App / family | Required checks or repairs |
| --- | --- |
| Home / Files | App catalog, desktop/folder selection, drag/drop, keyboard focus, file associations and Open With, context menus |
| Text Editor / Terminal / Settings | Move toward the shared app contract; text selection, IME, editing shortcuts, platform-dependent settings and terminal functions |
| Calculator / Clock | Shared app contract; deliberate fixed or responsive window sizing; keyboard and mouse parity |
| Paint / Sheet | Preserve document model/undo/selection; shared save lifecycle; horizontal and vertical scrollbars, resize grip and consistent toolbar |
| Graph | Make `.graph` openable from Files; use standard 16 px scrollbars and real click/drag handling rather than a painted 3 px indicator; preserve formula editing and PNG/G-code export |
| Calendar / Browser | Preserve responsive layout, shared controls and hit-testing; verify narrow/large windows, text reflow and navigation, and per-function network availability |
| Images | Fix the resize cache: rendered runs currently contain absolute positions and are cached by monochrome mode alone. Recompute or store image-local runs and scale/reposition on changes to the viewport |
| Music | Verify list, Now Playing and EQ resize behavior separately; keep media playback/backend decisions capability-based |
| Camera / Recorder / Monitor / Timer | These currently advertise flexible sizing despite substantially fixed Cardputer layouts. Either implement proper reflow or declare intentionally fixed sizing; never present a resize grip that merely creates empty unusable chrome |
| Radio | Maintain deliberate fixed sizing until a meaningful flexible design is implemented; capability-gate actual network and audio functions |
| Interceptor / Devices / MIDI | Keep their shared core where useful; feature/page-level availability, truthful simulation and consistent context actions/keyboard focus |
| Yacht | Standardize its independent 8 px scrollbar, pointer behavior and media capabilities; retain experimental status |
| HarbourTalk / Infoscope | Verify network-dependent actions and offline/unsupported states, selection, menus and adaptive layout |
| HarbourStack | See section 7: runtime, documents, keyboard/mouse navigation, clipping, appearance and WASM |
| StuntCopter | See section 6: restore the existing integration, not a new game implementation |

## 4. Stage 2 — Capability-based portability

Replace the coarse OS/mock branching with per-feature RuntimeCapabilities and backend providers. Keep existing `src/system/runtime.rs` as the migration point, not a new parallel system.

### Capability contract

A capability is independently probed and may change while the application is running:

- Available (real provider and usable resource)
- Disconnected (provider exists; required device absent)
- PermissionRequired / PermissionDenied
- Unsupported (no provider on this host)
- Simulated (explicit demo/test mode only)
- Error (provider/device failure, with recoverable explanation)

Separate compile-time provider availability, host permissions and live device availability. A capability snapshot may be cached, but it must be refreshed on device/permission changes and provider failures. Do not infer a real camera, audio device or GPIO bus merely because the host runs Linux. A USB/Bluetooth device can be attached or removed while the app remains open.

Candidate capabilities: display modes and backlight; battery and power controls; keyboard, mouse, touch and gamepad; audio input/output; MIDI input/output; camera; network access and interfaces; Wi-Fi/Bluetooth; USB, serial, GPIO, I2C and IR; filesystem read/write/import/export and process/terminal execution.

### Same built-ins, different available functions

All supported Harbour-owned built-ins should be present across Cardputer, Linux desktop/embedded, macOS/Windows desktop targets if supported, and WASM. Replace the web build's application allowlist with the common catalog and capability-aware providers. A browser permission, missing API, unsupported driver, absent device or sandbox restriction is a reason to disable a function with an explanation, not to hide the entire app.

| Function | Cardputer / embedded | Desktop | Browser/WASM |
| --- | --- | --- | --- |
| Core apps, files, Stack, games | Shared runtime | Shared runtime | Shared runtime with sandbox file/import/export provider |
| Camera, audio, MIDI | Probe connected devices/OS | Probe host devices/providers | Browser APIs where implemented, allowed and granted by user |
| Network, Bluetooth, serial, USB | Actual available providers | Actual available providers | Only explicit supported browser APIs; no assumptions about raw network or hardware access |
| GPIO, I2C, IR, battery, backlight, power | Where physically supported | Where genuinely supported | Generally unavailable unless a supported explicit provider exists |
| External processes/terminal | Actual permitted OS integration | Actual permitted OS integration | Disabled or a clearly identified future sandboxed alternative, never fake host access |

- [ ] Preserve real external-app discovery. An uninstalled Cardputer official app is not a Harbour built-in; do not manufacture a desktop/wasm placeholder tile for it. Retain explicit user visibility settings.
- [ ] For an unavailable function, the menu/tab/control shows a useful disabled state, reason and possible action (connect device, grant permission, choose provider). Keep useful offline features accessible.
- [ ] Mock data is available only in explicit test/demo modes, labeled Simulated; disconnects, provider errors and missing permissions must never masquerade as real data.
- [ ] Start workers only when their functions need them; stop and release devices on disconnect, app close or permission withdrawal.
- [ ] Do not auto-install drivers or assume OS access. Keep real hardware operations within the host's existing permission and user-consent mechanisms.

## 5. Stage 3 — Input, focus and context-menu standard

Unify existing SDL, evdev, gamepad and browser input adapters through one normalized input path; reconcile the existing input state/pointer structures rather than adding unrelated event types. See `src/platform/{evdev,keys,mouse,gamepad}.rs`, `src/input.rs`, `src/launcher/widgets.rs` and the input routing in the shell binary.

### Devices and events

- [ ] Multiple keyboards/mice/controllers, USB and Bluetooth hot-plug/unplug, device identities, button/axis capabilities, stable logical coordinates and key down/up/repeat/text/IME events.
- [ ] Route native window input through the appropriate OS/SDL provider; use evdev for device/framebuffer paths as appropriate. Prevent SDL + evdev duplicate events and duplicate touch-emulated mouse input.
- [ ] Preserve absolute and relative pointer semantics, scale/rotation/viewport transforms, wheel, click/double click, drag, hover and pointer capture. Route clicks to the actual hit target; draw and hit-test using the same geometry.
- [ ] On disconnect, focus loss, modal opening, app suspension or capture loss, synthesize necessary releases/cancel gestures and clear held keys/buttons/axes (including MIDI notes); never leave a stuck drag, note or movement.
- [ ] Make keyboard-only interaction complete; Cardputer Fn/Sym/arrow aliases, host modifiers and gamepad action mapping belong to adapters, not each app. Support touch and trackpad when available, with explicit gestures.
- [ ] Keep the app cursor-hiding/capture mechanism explicit and reversible, especially for games. Do not capture outside a focused app or keep system shortcuts inaccessible.

### Menus and focus

- [ ] Separate application menus (Alt/Ctrl+Tab and existing host gestures) from context menus.
- [ ] Right click on an object opens its context menu; right click on an unfocused window first focuses it and opens that object's menu in the **same** gesture. Right click on empty desktop opens the desktop menu. Avoid accidental click-through when closing a menu.
- [ ] Keyboard context action (Menu key/Shift+F10, plus a documented non-conflicting Cardputer and gamepad mapping) operates on the focused selection; touch long press provides the same action when supported. No operation should require a mouse.
- [ ] Use a shared context request (point or selection, target object/window) and the same command IDs, state and handlers as app menus. Keep a clearly specified fallback when no relevant context menu exists; do not conflate the app menu with a selection menu.
- [ ] Consistent left click, double click, selection, Ctrl/Cmd multi-select, drag/drop, context selection, wheel routing, menu dismissal via Esc and keyboard navigation. Map Cmd/Ctrl shortcuts at the platform boundary.
- [ ] Keep existing short Esc/back and long Esc/quit behavior on the device unless deliberately changed and documented. Resolve Tab/menu/IME gesture differences against the actual keymap; no conflicting or inaccessible shortcuts.

## 6. Stage 4 — StuntCopter built-in and games

Restore the **existing** StuntCopter Rust-port integration as a built-in Harbour app, not a new implementation or a recreation of original game assets. The historical adapter used a separate platform-independent crate. Recover the adapter from history, migrate it to the current Canvas, app lifecycle and capability APIs, and pin its dependency revision; do not reintroduce a second Cargo manifest or an implicit sibling checkout in public builds.

- [ ] Stable built-in ID `stuntcopter`, package registration, Games folder, menu, help, keyboard/mouse/gamepad mappings and focus-driven pause/resume.
- [ ] Existing game engine remains platform-independent; host owns input capture, drawing, audio output capability and lifecycle. Use shared timing and tests, not a platform-specific launch script.
- [ ] Separate private development integration from release packaging. The previous integration recorded unresolved primary-source/public-domain evidence and port-specific license questions. Verify actual redistribution rights for engine, artwork and audio, record attribution/notices and approve the distributable dependency/assets before enabling a public binary or package. Ordinary builds must stay reproducible without the private dependency until that gate is cleared.
- [ ] No new copying/reconstruction of the original game or its assets. If the redistribution gate cannot be cleared, leave the public build free of the game and keep the integration work separate.
- [ ] Remove Snake from the standard shipped app list, keep optional test assets/code only if useful, and update golden/demo scripts accordingly.

## 7. Stage 5 — HarbourStack and portable execution model

HarbourStack is the foundation for authored documents, small utilities, interactive art and games rather than only a game console. Preserve the working player, separate document model / parser / VM / rendering, and define a public, versioned native format with a compatibility importer for the supported HyperCard/HyperTalk subset.

- [ ] Merge/reconcile the desk-menu-stack feature work; document the subset that really runs, including known differences and unsupported commands.
- [ ] `.hstack` format version, asset references, validation, resource limits, deterministic execution where meaningful, error handling and a specified graphics/input API. Keep legacy files readable; do not silently reinterpret existing data.
- [ ] Add a clear read-only/import or editable/persistent policy; distinguish original imported files from Harbour documents. Save/dirty/reload must not silently discard user-editable field content where persistence is promised.
- [ ] For a large card on a small screen, support keyboard navigation/panning and ensure the focused control is visible; allow field focus without a pointer. Use shared scrollbars, card clipping, mouse hit tests, keyboard focus, and modal handling.
- [ ] Include stack package, assets and import/open support in native and WASM distribution. Provide an original sample stack, a documented authoring workflow, reference runtime and format/VM conformance tests.
- [ ] Add optional color attributes in the native format without breaking legacy monochrome stacks; unsupported old readers should fail clearly on features they cannot parse.
- [ ] Evaluate Pyxel, PICO-8 and LÖVE as separate runtime/integration or import adapters, not additions to the core language or assumptions of compatibility. Use legally available interfaces/runtimes and check each distribution/license requirement separately. A color display is a motivation for this work, not evidence that any of those runtimes already works. Avoid copying existing game assets or proprietary software interfaces. Define a small compatibility matrix and prove one original sample per supported adapter before claiming support.
- [ ] Keep the core offline-capable and host-independent. Desktop, WASM and embedded targets should agree with the same documented stack semantics. An editor/IDE and third-party runtime breadth are follow-on work, not blockers for a stable native player.

## 8. Stage 6 — Colour graphics and Appearance profiles

Harbour already draws into an RGB565 surface, with RGB/RGBA colour values and bitmap drawing primitives (`src/gfx/{color,surface,canvas,blit}.rs`). The main limitation is the five-tone UI, monochrome/three-tone icon processing and particular app models. Keep the renderer and use a colour-aware graphics API with legacy monochrome compatibility. No need for a new framebuffer architecture or full CSS engine.

### Settings and migration

```text
Settings
  Appearance
    Classic
      Palette (all existing palettes)
      Invert (existing behavior)
    Color
      Standard colour appearance
```

- **Classic:** preserve the current look, all shipped palettes, monochrome/grayscale assets, dither, existing font metrics and inversion behavior.
- **Color:** a coherent system-wide colour GUI: neutral window/control surfaces, functional colour accents, colour icons, semantic selections/disabled states, consistent readable text and pixel-aligned outlines. Retain bitmap fonts and hard-edged pixel graphics; do not imitate a proprietary GUI exactly.
- Keep the appearance choice distinct from panel capabilities and app/document colour. Changing appearance must not quantize, overwrite, or lose a colour document or image. A mono/gray physical panel can use the existing final output conversion; preserve the selected appearance setting and fall back visibly as needed.
- Proposed migration: older persisted palettes map to Classic and preserve their palette/invert; fresh installs default to Color on colour-capable panels, Classic on mono/gray panels. Store stable profile/palette IDs rather than UI-list indices. Existing palette names (including previous Classic Color) remain supported with unambiguous labels.
- Apply settings without restarting or resetting unsaved documents. Use sensible fallbacks if a profile or resource is missing/invalid; provide a safe recovery path in Settings.

### AppearanceManager; draw code separate from appearance

Evolve `ThemeManager` into an `AppearanceManager` (or an equivalent compatible API) with a single source of truth. Each app should ask for standard widgets and semantic style roles rather than handcoding the *appearance* of a button, border, menu, selection, list, tab, text field, slider or scrollbar.

Keep the widget layout/hit-test logic, drawing primitives and app-specific content logic in Rust. A JSON appearance profile, inspired by editor themes and CSS-like per-component rules, defines the appearance. A full CSS parser, runtime scripting and a new GUI markup engine are not necessary.

Suggested resource structure:

```text
assets/appearances/
  schema.json
  classic/
    appearance.json
    palettes/                 # stable IDs for existing palettes
  color/
    appearance.json
apps/<id>/
  <id>.desktop
  icons/
    classic.png
    color.png
  res/
```

Example schema sketch (illustrative values, not the final palette):

```json
{
  "version": 1,
  "id": "color",
  "colors": {
    "desktop.background": "#A3B5BC",
    "window.background": "#F4F4F4",
    "window.border": "#303030",
    "titlebar.active": "#4C7399",
    "titlebar.inactive": "#B8B8B8",
    "titlebar.text": "#FFFFFF",
    "menu.background": "#FFFFFF",
    "menu.item.selected.background": "#365F89",
    "menu.item.selected.foreground": "#FFFFFF",
    "button.normal.background": "#DDDDDD",
    "button.normal.border": "#404040",
    "button.pressed.background": "#A4BBD0",
    "button.disabled.foreground": "#797979",
    "field.focused.border": "#315FA8",
    "list.selection.background": "#BDD8EF",
    "scrollbar.track": "#C8C8C8",
    "scrollbar.thumb": "#EEEEEE",
    "graph.axis": "#404040",
    "graph.grid": "#C0C0C0",
    "graph.series.0": "#315FA8",
    "graph.series.1": "#B84539",
    "monitor.warning": "#C99627",
    "monitor.critical": "#BD3838"
  },
  "metrics": {
    "unit": 4,
    "menuBar.height": 16,
    "window.borderWidth": 1,
    "button.height": 24,
    "list.rowHeight": 16,
    "scrollbar.width": 16
  },
  "fonts": {
    "ui": "ChiKareGo2",
    "body": "MPlus",
    "monospace": "Shinonome"
  },
  "icons": { "variant": "color" }
}
```

- [ ] Define versioned, documented keys, types, valid ranges, defaults and deterministic fallback rules (base profile → selected mode/palette → optional user overrides; app-specific key → widget semantic role).
- [ ] Specify all component states, including normal, hover, focused, selected, pressed, disabled, inactive and checked, with room for app-specific data visualization roles. Use colour plus shape/label where colour alone would be ambiguous.
- [ ] Load/validate once, cache resolved values and redraw/reflow only as needed. Never parse JSON on a per-pixel hot path. Keep old YAML theme loading/mapping during migration; avoid maintaining multiple incompatible style definitions.
- [ ] Expose reusable widget renderers, e.g. button, text field and scrollbar, each receiving geometry, content and state; use the same metrics for draw and hit-test. Preserve legacy screenshots in Classic except intentional fixes. Geometry metrics are constrained to supported pixel/grid sizes and must cause layout invalidation when changed.
- [ ] Write an authoring guide for custom appearance profiles and a validator; user profiles must not contain executable code. A missing key must use an appropriate default rather than silently becoming white.

### Icons and graphic assets

The author will draw two original icon sets: **grayscale for Classic and colour for Color**. Do not rely on automated colourization as the main design. Classic uses the existing grayscale/ink-mask/palette path; Color preserves the authored RGBA colours. Use shared tiny system bitmaps where appropriate. Define supported icon cell sizes (e.g. 16/24/32 px) and nearest-neighbour integer scaling; use existing icon guideline and test legibility at native display size.

- [ ] Resolve icon variant by appearance. Preserve existing `icon.png` compatibility as a Classic fallback; a missing colour asset can temporarily use a visibly compatible fallback, but track each shipped app's authored pair before release.
- [ ] Keep external app icon metadata and source colours when Color is selected; do not persist lossy theme-recoloured originals. Cache by source/appearance/scale, invalidate on theme change, and separate original images from generated layers.
- [ ] Maintain asset credits and licensing. Do not recreate specific existing proprietary icons or import assets without authorization.

### Colour document formats (incremental)

Continue using the RGB565 renderer for final composite/presentation. Consider Mono1, Indexed4 (16 entries), Indexed8 (256 entries), and RGB565 sources/document surfaces. Indexed modes are optional document/sprite/palette representations, not a requirement to change the whole screen to indexed colour. Preserve precise 1-bit masks for fonts and existing documents, keep clear foreground/background/mask and palette semantics, and only implement additional compositing/transfers when required and tested.

- [ ] Extend the image asset pipeline to preserve colour and transparencies as appropriate; document existing alpha/mask limitations.
- [ ] Paint: keep current 1-bit document/PNG compatibility, add explicit indexed colour mode with palette, selection, fill, undo/redo, import/export tests and no hidden conversion. Plan 16-colour first; 256-colour when worthwhile.
- [ ] Graph: theme-aware axes/grid/selection and multiple distinguishable series; preserve exports and mono/gray behavior.
- [ ] Images/Music/camera/media: display full colour where the mode and hardware support it, with intentional mono/gray conversion rather than an accidental loss of the source.
- [ ] HarbourStack: opt-in colour attributes for native cards and controls, legacy cards remain valid; UI appearance and document colour stay separate.
- [ ] Other apps (Files, Sheet, Calculator, Settings, Monitor, MIDI etc.): use the Color profile's shared widgets and semantic roles so full-colour content and the shell feel like one environment. Do not leave them with unintended Classic-only chrome.

### Resolve existing design drift

Update `docs/DESIGN.md` from the audited implementation and chosen contract. It describes a 4 px scrollbar, 4 px margins, 32 px icon and 52 px Home cell height where the current branch's grid uses 16, 0, 24 and 48 respectively. Use 4 px as the base grid, 16 px standard rows and scrollbars, 16/24 px buttons and explicit 16/24/32 px icon variants as the starting contract. Confirm small-screen margin/cell rules and document intentional exceptions before editing.

Treat a piano roll, calculator key cluster, camera viewfinder, bitmap card and graph canvas as special content, not reasons to fork ordinary GUI furniture. In particular, Graph's 3 px bar and Yacht's 8 px bar are to be reconciled with the standard widget. Avoid accidental blank bands, overlapping resize grips, stale geometry, clipped dialogs and mismatched pointer targets. Responsive means meaningful reflow, not just stretching the background.

## 9. Stage 7 — Verification and release gate

Expand the existing headless and Golden Image infrastructure rather than replacing it. The current workflow runs library unit tests and a binary check; include integration, keymap, desk and appearance regression tests in CI, plus native target builds and a WASM build/smoke test.

| Dimension | Scenarios |
| --- | --- |
| Surfaces | 320 × 170 actual Cardputer face; 640 × 360 and 800 × 480 desk; resize, min size, scale/rotation and narrow/OSK state |
| Appearance | Classic every existing palette, inversion; Color; mono/gray output fallback; missing profile/asset recovery |
| Languages | English and Japanese, IME composition, long labels, text caret and editing |
| Input | Keyboard only, mouse, touch where supported, controller; click, double click, wheel, drag, context menus, focus/capture loss, device hotplug, no double events |
| Capabilities | Real device/backend, disconnected, denied, unsupported, explicit simulated; runtime changes while app is open; common built-in catalog |
| Documents | Open/edit/save/reopen, dirty replace/quit, cancel, failed save, bad input, file associations, legacy PNG/CSV/Graph/stack files |
| Windows | Foreground/background focus, right-click first activation, close, fixed vs flexible policies, resized image/scroll positions, idle/animation behavior |
| Engines | Document and stack conformance, legacy import/unsupported command errors, original sample, game adapter tests if distribution approved, deterministic reference frames |

- [ ] Every app can be discovered, opened, used or transparently degraded, and safely closed with its supported input devices.
- [ ] A single click/gesture has the defined result regardless of platform; unavailable hardware never crashes the app.
- [ ] Classic migration preserves data and visual identity. Color is coherent across every shipped application, and icon variants are present or intentionally documented.
- [ ] Data-loss regression tests pass; no silent dirty-document replacement.
- [ ] Verify on actual Cardputer hardware and at least one non-Cardputer desktop host, then a real WASM browser. Report what was tested, what was simulated, and what remains unsupported.
- [ ] Update README, GUIDE, DESIGN, architecture/appearance/stack specs, packaging notices and test scripts. All supported targets share an accurate feature matrix.
- [ ] Publish only redistributable assets/dependencies. Gate StuntCopter or any third-party runtime separately if authorization is outstanding.
- [ ] Preserve a reproducible, tagged source/build and sample files. Avoid declaring 0.6 complete until the mandatory gates pass.

## 10. Implementation PR sequence

Keep changes reviewable. Each implementation PR should have a narrow scope, tests and a migration note where relevant.

1. **P0** Document replacement/save lifecycle, file association registry, reproducible baseline.
2. App contract/catalog migration; reconcile desk/stack branch; shared command descriptors and fix obvious resize bugs.
3. Capability registry/providers, common build catalog, disabled feature UX and mock-only simulation.
4. Normalized input/devices, focus/capture, context menus, keyboard and touch/controller parity.
5. Appearance profile schema and Classic adapter/migration; Color widget profile and authored dual icon pipeline.
6. App-specific repairs and coherent Color appearance; indexed-colour/document features incrementally.
7. HarbourStack native/WASM player, spec/conformance, colour and input fixes; investigate optional runtime adapters independently.
8. Existing StuntCopter integration subject to the distribution gate; remove Snake from standard packaging; verify game lifecycle.
9. Full regression matrix, documentation, release packaging and target verification.

Stages can overlap after the save-lifecycle blocker is addressed, but do not merge broad visual changes without the baseline or publish unsupported feature claims. The first stable milestone is a consistent, portable shell and native stack player; additional game runtimes and expanded color authoring can have separately versioned milestones when needed.
