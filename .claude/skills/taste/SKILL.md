---
name: taste
description: HomeCloud's visual standard — design tokens, component conventions, icon rules, and the checks a screen must pass before it ships. Use when writing or changing any UI in apps/web, when adding a component or a page, or when reviewing how something looks.
---

# HomeCloud's visual standard

`AGENTS.md` asks for "Taste Skill principles, especially Photos, Memories,
shares, onboarding, and public pages. Do not force landing-page aesthetics into
dense file-management UI." This file is that standard, written down so it is
enforceable rather than a matter of whoever is typing.

## The one-line brief

**A quiet tool for looking after your own things.** Not a product demo. The
interface should feel closer to a well-made file manager than to a marketing
site: content is the subject, chrome recedes, and nothing decorative competes
with a person's own photos and files.

## Three rules that decide most arguments

1. **The content is the subject.** A photo wall is photos, not cards with
   photos in them. A file list is names, not a grid of controls with names
   squeezed between. When space is short, the user's data keeps it and our
   chrome gives way.
2. **Say the true thing plainly.** Empty states, limits, and failures are
   written out in words a person would use. If the product cannot do
   something — keep a version of a change it did not make, show what is in a
   folder you only have an upload link for — the interface says so where
   someone would otherwise assume.
3. **Density is a feature, not a failure.** File management is dense work.
   Do not add breathing room that pushes rows off the screen, and do not
   import landing-page scale (huge type, deep padding, hero blocks) into
   Files, Search, Trash or Settings.

## Tokens

Defined in `apps/web/app/globals.css`. **Use the token, never the literal.**
A new hardcoded `0.6rem` is how a design system dies.

### Spacing — 4px grid, two deliberate half-steps

| Token | Value | Use |
|---|---|---|
| `--space-1` | 0.25rem | hairline gaps, icon-to-label |
| `--space-2` | 0.375rem | tight gaps inside a control or row |
| `--space-3` | 0.5rem | default gap between related things |
| `--space-4` | 0.75rem | gap between controls |
| `--space-5` | 1rem | padding inside a panel |
| `--space-6` | 1.5rem | gap between groups |
| `--space-7` | 2rem | gap between sections |
| `--space-8` | 3rem | page-level separation |
| `--space-9` | 4rem | rare; full-page empty states |

`--space-2` (6px) and `--space-4`'s neighbours exist because the codebase
already used them heavily and they read better than the pure grid for tight
row work. They are the only off-grid values allowed.

### Radius

| Token | Value | Use |
|---|---|---|
| `--radius-sm` | 0.375rem | inline chips, small marks |
| `--radius-md` | 0.5rem | buttons, inputs, list rows |
| `--radius-lg` | 0.75rem | panels, dialogs, photo tiles |
| `--radius-round` | 50% | avatars, circular checks |

### Type

| Token | Value | Use |
|---|---|---|
| `--text-xs` | 0.75rem | captions over photos, badges |
| `--text-sm` | 0.8125rem | secondary metadata, compact controls |
| `--text-md` | 0.875rem | the workhorse: rows, buttons, most UI |
| `--text-body` | 1rem | prose a person reads in sentences |
| `--text-lg` | 1.0625rem | section leads |
| `--text-xl` | 1.25rem | dialog titles |

Page titles are a bare `<h1>`, styled once in `globals.css` with `clamp()`
so they scale with the viewport rather than stepping at a breakpoint. A
page never sizes its own title — that is how Home, Search and the share
page ended up with three different ones. Never set a font size in `px`.

The typeface is Inter, bundled with the app (`@fontsource-variable/inter`).
Nothing is fetched from a font service: that would tell it who opened a
private library.

**No letter-spaced capitals.** Not for eyebrows ("SHARED FROM…"), not for
section labels ("PASSKEYS"). A subheading is the heading's voice one step
down: sentence case, weight 600. The only tracked text is a code a person
copies character by character (a pairing code, a recovery code).

### Colour

The existing colour tokens are the whole palette: `--background`,
`--surface`, `--surface-hover`, `--surface-selected`, `--border`, `--text`,
`--text-muted`, `--focus`, `--danger`. **Do not add a colour.** If something
needs to stand out, it needs `--focus` or weight, not a new hue. Every token
has a dark-mode value; anything you add must too.

Tokens that are not hues, and so do not break that rule:

| Token | Use |
|---|---|
| `--on-focus` | text and icons on a `--focus` fill (the primary button) — white in light mode, near-black in dark, where `--focus` is pale |
| `--shadow-overlay` | what floats: menus, dialogs, toasts |
| `--shadow-panel` | the faint lift of a resting panel and of the selected option in a segmented control |
| `--viewer` | behind an opened photo or file; dark in both themes |
| `--backdrop` | what a dialog dims behind it |
| `--on-photo`, `--scrim`, `--scrim-soft`, `--scrim-gradient` | marks over a photo; a photo has no theme, so these are the same in light and dark |

A hover on a filled control mixes it toward `--text`
(`color-mix(in srgb, var(--focus) 88%, var(--text))`), never a
`brightness()` filter. "On" is shape, not a new colour: a favourite is a
filled star, not a gold one.

The TV view (`app/tv`) is the one place with its own palette: `--tv-*`
tokens scoped to `.tv` in `tv-layout.module.css`, because a television is
dark whatever the phone prefers. Literal colours live only in those two
token blocks.

Colour is never the only signal. A destructive action says "Delete", a
selected tile carries a check, an error carries text.

### Controls

| Token | Value | Use |
|---|---|---|
| `--control-height` | 2.25rem, 2.75rem for a finger | buttons, inputs, selects |
| `--control-height-compact` | 2rem, 2.75rem for a finger | icon buttons in a row, breadcrumbs |

**The tokens grow by themselves** at phone width or with a coarse pointer
(`globals.css`), so a control that uses them is 44px wherever a finger is.
Never write a control height as a literal, and never raise one per component.

## Layout rules

- **Two widths matter: 390px and 320px.** Every screen is checked at both.
- Wide content (tables, code, diagrams) scrolls inside its own
  `overflow-x: auto` container. **The page body never scrolls sideways.**
- A flex child that contains a text input needs `min-inline-size: 0`, or the
  input's intrinsic width pushes its neighbours off the screen.
- When a table has more than three row actions, give the columns explicit
  widths at phone width. The automatic algorithm hands the name column
  whatever is left, which is nothing.
- Bottom navigation is fixed; leave room for `env(safe-area-inset-bottom)`.

## Patterns

Use these rather than inventing a variant on the page.

- **Lists are hairline rows.** A file, a search result, a person, a
  shared link, a trashed item: one row, divided from the next by a 1px
  `--border` line, with quiet buttons (icon + word) at the end — the file
  list is the model. Not a stack of bordered cards, and never a card
  inside a panel. Long names truncate with an ellipsis on the text's own
  box (`text-overflow` does nothing on a flex row) or wrap with
  `overflow-wrap: anywhere`.
- **Row actions are quiet buttons, not blue text links.** A link that
  does something (Download, Show in Files) takes
  `buttonStyles.button + buttonStyles.quiet` and an icon. In a file row
  Download, Share and the menu are icons alone, with a hidden name that
  says what and to which ("Download notes.txt"); the rest is in the menu,
  in words.
- **The name opens the thing.** A folder in place, a file in the viewer
  (`components/viewer/viewer.tsx`), the same one from Files, Photos,
  albums, Search and Home. Blue underlined
  text is for links inside a sentence.
- **Choosing a view is a segmented control** —
  `components/ui/segmented.module.css` (`.group`, `button.option`). The
  selected option is raised out of the track (`--surface` with
  `--shadow-panel`); a filled primary button would read as an action.
  Photos' views, Search/Ask and list/grid all use it.
- **Every page starts with `PageHeader`**: title, at most one sentence,
  and the page's actions on the right. One primary button per page.
- **Settings, Shared links and other subjects are `Panel`s**
  (`components/settings/panel.tsx`): title, one sentence, then rows and
  controls. Never a panel inside a panel.
- **Never `window.prompt`, `confirm` or `alert`.** `askFor` for a short
  text, `confirmThat` for a question (`components/ui/ask.tsx`), `Dialog`
  for anything larger. They are Radix underneath, which is where the focus
  trap and Escape come from; do not write another.
- **Undo beats "are you sure?"** Something that can be taken back happens
  at once and says so in a `toast` with Undo. Ask first only for what
  cannot be: deleting forever, removing a person, cutting off a device.
- **What happened is a toast; what went wrong stays on the page** as an
  `ErrorState` beside the thing, with a way to try again.
- **A thing looks the same everywhere.** `ItemPicture` draws a file or
  folder in Files, Search, Home and Trash.
- **Home is the person's content, not a dashboard.** No greeting
  ("Welcome back, …") and no cards that repeat the navigation. The title
  is the library's name, one plain sentence says what is there, then
  memories.
- **Inputs are `form.module.css`.** A public page's password field is the
  same input as the sign-in form's.
- **No navigation for a signed-out visitor.** The sign-in and setup
  screens have no bar: every destination in it would lead back to the
  form. It stays while loading and when the server cannot be reached,
  where it is the way to move on.

## Icons

Icons are labels' companions, never their replacement.

- **One family, one weight.** Lucide, through `components/ui/icon.tsx`,
  which gives each a name for what it means here. Never import Lucide in a
  screen. `1.75` stroke, `currentColor`, sized to the text beside it.
- **Never icon-only for a destructive or ambiguous action.** "Delete" keeps
  its word. An icon may carry an action alone only when it is universally
  understood *and* it has an accessible name and a `title` (the star on a
  photo tile, Download and Share in a file row, Close).
- Decorative icons take `aria-hidden="true"`; the adjacent text is the name.
- Icons sit at `--space-1` from their label, vertically centred.
- No emoji as interface iconography. Emoji render differently on every
  platform and cannot inherit colour or weight.

## Motion

Motion is decoration and is never the only signal that something changed.
Everything honours `prefers-reduced-motion`, which `globals.css` already
enforces globally. Transitions are 150–200ms and only on `opacity` and
`transform`.

## Before a screen ships

Both of these, in this order. Neither alone is enough.

1. **Measure it.** At 390px and 320px, in light and dark: no horizontal overflow on the page,
   no interactive target under 44px, focus visible on every control, and the
   accessible name of every control says what it does and to what.
2. **Look at it.** Take the screenshot and actually look. A layout can pass
   every measurement and still be wrong — five verbs stacked vertically in a
   file row passed the audit and turned a two-file folder into a full
   screen. **The numbers say "not broken"; only your eyes say "good".**

If the two disagree, the screenshot wins.
