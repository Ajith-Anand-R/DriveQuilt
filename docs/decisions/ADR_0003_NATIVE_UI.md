# ADR-0003: Iced as Primary Native Desktop UI

- **Status:** Proposed (compile/RAM/a11y validation required at start of Phase 5)
- **Context:** Alpha Nexus requires a native, GPU-accelerated Rust desktop interface with zero Electron/Node/WebView dependency, permissive licensing, and virtualized large file lists.
- **Alternatives:** `egui 0.38.1` (great for dev tools, weaker consumer styling), `gpui 0.3.0` (very fast, younger standalone ecosystem/docs), `slint 1.19.1` (`GPL-3.0-only` or commercial license friction), `dioxus 0.7.10` (WebView contradicts native-first goal).
- **Selected Approach:** Select `iced 0.14.0` (`MIT`) as primary candidate, isolating all UI state inside `apps/desktop`.
- **Tradeoffs:** `iced 0.14.0` was last published `2025-12-07`; must verify AccessKit screen reader support, virtualized table ergonomics, and idle RSS on reference hardware before committing fully in Phase 5.
- **Consequences:** Clean Elm architecture, zero license risk, aligned with COSMIC desktop ecosystem.
- **Reconsider If:** Phase 5 prototype shows idle RAM far above target, broken Windows AccessKit, or stalled upstream maintenance — then re-evaluate `egui` / `gpui`.
