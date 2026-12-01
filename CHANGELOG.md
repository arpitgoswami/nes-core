## [0.6.0] - 2026-12-01

### Changed

- The desktop interface has been rebuilt around a single design system: Inter
  with Geist Mono, a near-black surface palette, hairline rules and one phosphor
  accent reserved for state. Pages now carry a section label, a display title
  and a one-line description, and the top tab strip is replaced by a left
  navigation rail with an always-visible audio, controller and version status.
- The library is led by a cover-story hero: the focused game sets the type, its
  mapper and play time are shown as specs, and the actions sit underneath. Game
  tiles are quieter cards that lift and ring in the accent colour on focus.
- Settings uses switch rows instead of checkboxes, the game screen has a
  compact transport bar and a mono telemetry line, and toasts are quieter.

### Added

- Application icon: a phosphor pixel mark drawn for the taskbar and window, and
  embedded into the Windows executable (`.ico`) alongside product metadata.
- A `Release` workflow that builds the Windows executable on every `v*` tag and
  attaches `nes-core-windows.zip` to the GitHub release.

