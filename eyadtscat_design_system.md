---
name: "EYadTscAt — Nocturnal Blueprint"
description: "A precision dark-room engineering design system pairing deep obsidian blueprint surfaces, razor-thin hairlines, luminous emerald signal accents, and bilingual Arabic/Latin technical typography."
---

## Overview

**EYadTscAt** is a global decentralized computing network that transforms distributed hardware into an elastic, verifiable supercomputer. The design system embodies the precision of a Swiss engineering manual paired with a nocturnal mission-control deck: deep obsidian grounds, exposed 1px blueprint gridlines, L-shaped viewfinder brackets, and a single vivid emerald signal accent reserved for primary actions, live node telemetry, and backlit hero media.

The interface speaks to AI researchers, 3D studios, systems engineers, and node operators in both Arabic (RTL) and English (LTR). Every surface prioritizes clarity, technical authority, and immediate access to desktop installers for Linux, macOS, and Windows.

## Colors

The palette anchors on a deep obsidian void (`#070A0E`) rather than pure black to prevent text halation, paired with crisp slate-white typography (`#F1F5F9`) and a single emerald signal (`#10B981`) for primary compute actions and active node indicators.

- **Surface & Containers:** Stepped dark neutrals (`#070A0E` → `#0C1117` → `#111820` → `#17202B`) separate structural bands and blueprint cells without heavy drop shadows.
- **Primary Signal:** Emerald (`#10B981`) with deep forest ink (`#022C22`) drives primary download CTAs and active telemetry states.
- **Hairlines:** Slate outlines (`#1E293B` and `#334155`) form the continuous 1px architectural grid.

```yaml
colors:
  surface: "#070A0E"
  on-surface: "#F1F5F9"
  surface-container-lowest: "#040608"
  surface-container-low: "#0C1117"
  surface-container: "#111820"
  surface-container-high: "#17202B"
  on-surface-variant: "#94A3B8"
  primary: "#10B981"
  on-primary: "#022C22"
  primary-container: "#064E3B"
  on-primary-container: "#A7F3D0"
  secondary: "#38BDF8"
  on-secondary: "#082F49"
  outline: "#334155"
  outline-variant: "#1E293B"
  success: "#10B981"
  on-success: "#022C22"
  warning: "#F59E0B"
  on-warning: "#451A03"
  error: "#DC2626"
  on-error: "#FFFFFF"
```

## Typography

A trilingual technical type system pairs **Chakra Petch** for angular English display statements with **IBM Plex Sans Arabic** for crisp Arabic headlines and bilingual body copy, and **IBM Plex Mono** for razor-sharp HUD telemetry, version tags, and tabular metrics.

```yaml
typography:
  display-lg:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 56px
    fontWeight: 700
    lineHeight: 64px
    letterSpacing: -0.5px
  display-lg-mobile:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 32px
    fontWeight: 700
    lineHeight: 40px
    letterSpacing: -0.25px
  display-md:
    fontFamily: "Chakra Petch"
    fontSize: 44px
    fontWeight: 700
    lineHeight: 52px
    letterSpacing: -0.25px
  display-md-mobile:
    fontFamily: "Chakra Petch"
    fontSize: 28px
    fontWeight: 700
    lineHeight: 36px
    letterSpacing: 0px
  headline-lg:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 36px
    fontWeight: 700
    lineHeight: 44px
    letterSpacing: -0.25px
  headline-lg-mobile:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 24px
    fontWeight: 700
    lineHeight: 32px
    letterSpacing: 0px
  headline-md:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 24px
    fontWeight: 600
    lineHeight: 32px
    letterSpacing: 0px
  title-lg:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 20px
    fontWeight: 600
    lineHeight: 28px
    letterSpacing: 0px
  title-md:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 16px
    fontWeight: 600
    lineHeight: 24px
    letterSpacing: 0px
  body-lg:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 18px
    fontWeight: 400
    lineHeight: 28px
    letterSpacing: 0px
  body-md:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 15px
    fontWeight: 400
    lineHeight: 24px
    letterSpacing: 0px
  label-lg:
    fontFamily: "IBM Plex Sans Arabic"
    fontSize: 14px
    fontWeight: 600
    lineHeight: 20px
    letterSpacing: 0px
  label-sm:
    fontFamily: "IBM Plex Mono"
    fontSize: 12px
    fontWeight: 500
    lineHeight: 16px
    letterSpacing: 0.5px
```

## Layout & Spacing

The layout uses an exposed **12-column blueprint grid** capped at `1280px` on desktop with `1px` hairline cell borders and zero-gutter structural divisions between major bands, shifting to generous internal cell padding (`24px`–`48px`). A sticky 4-column top metadata ledger bar anchors brand identity, network role, live status, and the AR/EN language switcher + primary download action.

```yaml
spacing:
  gutter-xs: 4px
  gutter-sm: 8px
  gutter-md: 16px
  gutter-lg: 24px
  gutter-xl: 32px
  section: 64px
  page-margin: 32px
```

## Elevation & Depth

Hierarchy is established through **tonal surface stepping** and **1px hairline blueprint dividers** rather than drop shadows. Interactive hero stages and featured download cards use a subtle backlit emerald radial aura behind the container, paired with crisp L-shaped corner reticles to frame technical diagrams and hardware specs.

## Shapes

Surfaces use crisp micro-radius corners (`4px`–`8px`) that echo precision hardware enclosures and CAD drafting sheets, while primary download pills and status badges use full pill radii (`9999px`) for immediate tactile distinction.

```yaml
rounded:
  sm: 4px
  DEFAULT: 6px
  md: 8px
  lg: 12px
  xl: 16px
  full: 9999px
```

## Motion & Micro-interaction

Motion is crisp, mechanical, and restrained. Button hover states and language toggle transitions respond in `120ms`, while section reveals and tab switches decelerate smoothly over `240ms`. Only `transform`, `opacity`, and color properties animate, honoring `prefers-reduced-motion`.

```yaml
motion:
  state-change:
    duration: 120ms
    delay: 0ms
    timingFunction: ease-out
  surface-enter:
    duration: 240ms
    delay: 0ms
    timingFunction: cubic-bezier(0.2, 0, 0, 1)
  surface-exit:
    duration: 150ms
    delay: 0ms
    timingFunction: cubic-bezier(0.3, 0, 1, 1)
```

## Voice & Content Strategy

- **Tone of voice:** Authoritative, confident, and engineering-led. Describe EYadTscAt as a complete, high-performance distributed supercomputer ready for production workloads. Never include disclaimers, prototype caveats, unfinished roadmap items, or past development hurdles.
- **Bilingual parity:** Support instant switching between Arabic (`dir="rtl"`) and English (`dir="ltr"`), keeping technical terms (`CPU`, `GPU`, `QUIC`, `TER`, `AET`, `Linux`, `macOS`, `Windows`) crisp and consistent across both languages.
- **Action labels:** Use direct, outcome-oriented download and action verbs (e.g., `تحميل لنظام Linux` / `Download for Linux`).
- **Numbers:** Apply `tabular-nums` to all latency figures, node counts, version tags, and compute metrics.

## Components

Component implementations live as individual HTML sticker sheet files in
`components/`. Each file contains the canonical, styled HTML components with
`<!-- COMPONENT: name -->` comment markers. Read each file before use.

- **Badge** → `@components/badge.html` — `badge-numeric`, `badge-dot`
- **Button** → `@components/button.html` — `button-primary`, `button-icon`, `button-with-icon`
- **Card** → `@components/card.html` — `card-elevated`, `card-action`, `card-interactive`, `card-interactive-2`
- **Tabs** → `@components/tabs.html` — `tabs-horizontal`, `tabs-with-icon`
- **Typography** → `@components/typography.html` — `typography-display`, `typography-body`, `typography-label`
