# RuScore design

Rules for every screen. Agreed 2026-12-22, not yet built.

## Controls

- One height: 28 px for buttons, fields, drop-downs, steppers and segmented choices, in toolbars, dialogs and side panels. Palette cells and on-screen piano keys keep their own sizes.
- Corner radius 4 px (dialogs 8 px).
- Three buttons:
  - **Primary**: solid accent, white text. At most one per view (Save, Create, Recover).
  - **Secondary**: field background with a 1 px border. Every other dialog and panel button.
  - **Flat**: no fill or border at rest, soft fill on hover. Toolbars, transport, menus.
- **Selected or on**: pale blue fill, 1 px accent border, blue text (white text in dark). Used for toolbar toggles, voices, durations, palette cells and segmented choices. Solid accent is only for the primary button.
- **Focus**: a separate 2 px ring, so it never looks like "selected".
- One-of-several choices (theme, Major/Minor, wizard steps, time presets) are joined segments.
- Fields and drop-downs look the same everywhere: field background, 1 px border.
- Icon-only buttons have a tooltip with name and shortcut.

## Dialogs

One frame for Settings, New score, Shortcuts, Unsaved changes, Recover and Selection filter.

- Title at top left, 18 px. Body padding 20 px. Divider above the footer.
- Footer actions on the right: secondary first, primary last. A destructive choice ("Don't save", "Discard") sits at the left.
- Widths: 400 (question), 560 (form), 720 (lists).
- Dismiss reads **Cancel** when it throws work away and **Close** when nothing is lost. Esc does the same and is named in the tooltip, not the label.
- A body taller than the window scrolls, with a visible scroll bar.
- Settings applies every change at once and has only **Close**. No Save.
- Selection filter stays a floating window that does not block the score, with the same title and control styles.

## Mixer

- A panel across the bottom (F10): one 124 px strip per instrument, scrolling sideways, then Metronome and Master, which stay in view.
- Faders move with the pointer from where they are grabbed, never jump on a click, and return to their default on a double-click. A tick marks the default.
- Volume reads in decibels, 0.0 dB at the default. Pan reads in percent left or right.

## Type

| Role | Size |
|---|---|
| Dialog and panel title | 18 |
| Section title | 14 |
| Body and controls | 13 |
| Hint and status | 12 (nothing smaller) |

The start page wordmark is the one exception. No all-caps headings.

## Color

| Token | Light | Dark |
|---|---|---|
| Window | `#f8f9fb` | `#202226` |
| Panel | `#f0f2f5` | `#24262a` |
| Field | `#ffffff` | `#2e3238` |
| Border | `#c8ced8` | `#3e424a` |
| Muted text | `#565c68` | `#9aa0aa` |
| Accent (fills) | `#1a6dd4` | `#1a6dd4` |
| Selected fill / text | `#d6e7fd` / `#124ea0` | `#304868` / `#ffffff` |
| Error text | `#b3261e` | `#f26c6c` |

Text meets 4.5:1. No colors written directly in widget code; they come from `theme.rs`. Both themes set the same states.

## Words

- "Bar", never "Measure". "Instrument", not "part", in anything the user reads.
- Sentence case for titles, buttons and menu items ("Score settings").
- Shortcuts appear in tooltips and menu columns, not in button labels or titles.
- Buttons name the action ("Add", "Delete instrument").
- A trailing "..." only when another window or menu opens.
