# Design System (Planned — Phase 5)

Alpha Nexus aims for a calm, fast, high-trust native desktop aesthetic inspired by mature file managers and developer utilities—clean hierarchy, zero clutter, unmistakable data-status indicators.

## Visual Principles
- **Clarity Over Decoration:** File names, sizes, physical provider badges, and offline/sync status take priority over decorative gradients.
- **Themes:** First-class **Light** and **Dark** themes following OS preference by default with explicit manual override.
- **Typography:** Native sans-serif UI font with **tabular numerals** for file sizes, capacities, transfer speeds, and percentages (prevents layout jitter!). Monospace strictly for paths, hashes, and CLI snippets.
- **Color Semantics (Accessible Contrast ≥ 4.5:1):**
  - Primary Accent: Clean slate/indigo for focus, selection, and primary actions.
  - Healthy / Online: Muted green.
  - Warning / Shared Quota / Degraded / Offline: Amber (always paired with text/icon — never color alone!).
  - Error / Integrity Failure / Destructive: High-contrast red.
- **Iconography:** Crisp consistent vector icon set with clear provider glyphs and file-category icons.
- **Motion:** Subtle, interruptible progress/transition cues respecting OS reduced-motion preferences.
