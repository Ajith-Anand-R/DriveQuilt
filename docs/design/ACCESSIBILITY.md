# Accessibility Plan (a11y)

Target: Strong alignment with **WCAG 2.1 AA** principles adapted for native desktop (`iced` + **AccessKit**).

## Requirements
- **Keyboard-First Navigation:** Every action reachable without a mouse (`Tab`/`Shift+Tab`, arrow keys in file lists, `Enter` open, `Ctrl+K` search, `F2` rename, `Delete` trash/remove with confirm, `Esc` dismiss modal).
- **Screen Reader Semantics:** Expose roles, labels, states, and announcements via AccessKit (Windows Narrator / NVDA, Linux AT-SPI2 / Orca, macOS VoiceOver). Validate real screen reader behavior in Phase 5!
- **Visible Focus Rings:** Never remove focus indicators; ensure high contrast against both light and dark surfaces.
- **Color Independence:** Never convey health, errors, or offline state by color alone — always pair with icons and text labels.
- **Contrast & Scaling:** ≥ 4.5:1 text contrast, ≥ 3:1 UI component boundaries, respect OS DPI scaling and font zoom (`100%–200%`).
- **Reduced Motion:** Disable non-essential animations when OS reduced-motion setting is enabled.
