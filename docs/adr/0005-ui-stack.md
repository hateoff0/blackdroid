# 0005 – UI stack: Tauri 2 + Vue 3 for launcher, sidebar, overlay

- **Status:** accepted (conditional on gate S4)
- **Date:** 2026-10-20
- **Decisions:** D5, D9
- **Gate:** S4 — Tauri client inside bdroid-shell on NVIDIA

## Context

Three UI surfaces (launcher, in-window sidebar, HUD overlay) must feel like one
product. A single web stack gives design tokens, i18n (en/ru) and shadcn-grade
components for the price of one frontend framework. The known risk is WebKitGTK on
NVIDIA inside a nested compositor (blank windows, flicker, crashes on resize) —
documented in the community, unmeasured for our stack.

## Decision

All UI is **Tauri 2 + Vue 3** (Composition API, TS strict, Pinia, VueUse,
shadcn-vue, Tailwind 4, vue-i18n, Bun tooling). The launcher is a normal window;
sidebar/overlay are additional webview windows parented into `bdroid-shell`. The
Rust side is minimal: exactly two commands (`rpc`, `subscribe`) over the
`bdroid-client`; generated TS types are planned; strict CSP, no remote
content, no fs/shell plugins. egui (via smithay-egui) is the recorded fallback for
sidebar/overlay only.

## Consequences

- One design system (tokens.css) for all surfaces; the brand book lives in `docs/design/`.
- Security surface is small and auditable: 2 commands + CSP (documented in SECURITY.md).
- S4 must measure: start ≤ ~1 s, RSS ≤ ~150 MB, no flicker/blanking on NVIDIA,
  both on the dev GPU and a non-NVIDIA check before v1.0.
- If S4 fails: launcher survives (it runs on the host desktop, where WebKit is fine
  with `WEBKIT_DISABLE_DMABUF_RENDERER` as documented mitigation); sidebar/overlay
  move to egui, losing web-design unity — recorded cost.

## Alternatives

- **egui everywhere** — best technical fit inside Smithay, weakest product design
  (custom widgets, i18n, fonts cost); kept as fallback for in-window surfaces.
- **GTK4/libadwaita** — GNOME-shaped design language, weak on NVIDIA nested case too.
- **Qt/QML** — GPL-legal fine, heavier, third design language nobody maintains for us.
