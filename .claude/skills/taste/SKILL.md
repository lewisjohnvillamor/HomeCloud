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

**A contact sheet.** Black film on white paper, bold narrow lettering, and
one red pencil. It is how photographers have always looked through their
pictures: every frame whole, in order, numbered, the good ones ringed by
hand. The photos are the only colour on the page.

When something new is needed, ask what it would be on the light table. If it
is none of these, it probably should not be there:

- **Paper** is the page. Nothing resting on it is rounded or shadowed, and
  only a choice or a field is boxed. A section starts with a heavy ink line;
  its rows are divided by hairlines.
- **Film** is where photos are. It runs to the edges of the page and is the
  same black in light and dark.
- **Lettering** is one narrow family. Titles are large, heavy and narrower.
- **The pencil** marks what a person chose, and nothing else.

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
   import landing-page scale (deep padding, hero blocks) into Files, Search,
   Trash or Settings. The title is the one large thing on a page.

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

### Lines and edges

Everything is square; there is no radius scale. `--rule` is the 2px ink line
that starts a section or closes a table's head. `--gutter` is the margin at
the side of the page and of the film, so the first frame lines up with the
words above it. `--top-bar` is the height of the bar across the top, zero on
a phone; use it for anything sticky.

### Type

| Token | Value | Use |
|---|---|---|
| `--text-edge` | 0.6875rem | the print along the edge of the film, and nothing else |
| `--text-xs` | 0.75rem | captions over photos, badges |
| `--text-sm` | 0.8125rem | secondary metadata, compact controls |
| `--text-md` | 0.9375rem | the workhorse: rows, buttons, most UI |
| `--text-body` | 1rem | prose a person reads in sentences |
| `--text-lg` | 1.0625rem | section leads |
| `--text-xl` | 1.25rem | dialog titles |

Page titles are a bare `<h1>`, styled once in `globals.css` with `clamp()`
so they scale with the viewport rather than stepping at a breakpoint. A
page never sizes its own title — that is how Home, Search and the share
page ended up with three different ones. (Files, where the list is one of
three columns, is the exception.) Never set a font size in `px`.

The typeface is Archivo, at three widths: text at `font-stretch: 88%`,
headings over film and in dialogs at 80%, page titles at 76%. The width does
the work a second typeface would. It is bundled with the app
(`@fontsource-variable/archivo`).
Nothing is fetched from a font service: that would tell it who opened a
private library.

**No letter-spaced capitals.** Not for eyebrows ("SHARED FROM…"), not for
section labels ("PASSKEYS"). A subheading is the heading's voice one step
down: sentence case, weight 750. The only tracked text is a code a person
copies character by character (a pairing code, a recovery code).

### Colour

Ink, paper and one red. **Do not add a colour.** Every token has a dark-mode
value; anything you add must too.

| Token | Use |
|---|---|
| `--background`, `--text`, `--text-muted`, `--border` | paper, ink, faded ink, hairlines |
| `--surface-hover`, `--surface-selected` | under the pointer; ticked |
| `--focus`, `--on-focus` | ink again: the primary button and the keyboard's ring, and what is written on it |
| `--pencil` | **the red pencil: a favourite's ring, a tick, a place on the map.** Never a button, a badge or a link |
| `--film`, `--film-print` | film, and the cream print along its edge; the same in light and dark |
| `--danger` | a destructive button or an error: a different red, always with a word |
| `--shadow-overlay`, `--backdrop` | menus, dialogs and toasts, the only things with a shadow |
| `--viewer`, `--on-photo`, `--scrim`, `--scrim-soft`, `--scrim-gradient` | behind and over a photo; the same in light and dark |

**What is current is the palette turned over**: white on ink for the open
folder, the settings page, the file in the preview. A row does it by
redefining `--text`, `--text-muted` and `--surface-hover`, so everything in
it follows. In a bar or a set of views it is a thick line instead.

On film the keyboard's ring is `--film-print`; ink on black is no ring.

The TV view (`app/tv`) keeps its own `--tv-*` tokens in
`tv-layout.module.css`, because a television is dark whatever the phone
prefers; its accent is the film's cream. Literal colours live only in those
two token blocks.

Colour is never the only signal. A destructive action says "Delete", a
selected frame carries a check, an error carries text.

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
- From 48rem there is one bar across the top; below that, one along the
  bottom. Words, without icons.
- Bottom navigation is fixed; leave room for `env(safe-area-inset-bottom)`.

## Patterns

Use these rather than inventing a variant on the page.

- **Photos go on film** (`components/film`). A `film.strip` holds
  `film.frame`s, each sized by `frameStyle(item)`. Frames share out a line by
  their shape, so lines are level and pictures are whole. The edge print is
  the frame's number and, where there is room, its date. What is left at the
  end of the last line stays black.
- **A favourite is ringed** (`<Ring />`). The star button that does it
  appears on hover or focus, and in the viewer.
- **Lists are hairline rows.** A file, a search result, a person, a
  shared link, a trashed item: one row, divided from the next by a 1px
  `--border` line, with quiet buttons (icon + word) at the end — the file
  list is the model. Not a stack of bordered cards. Long names truncate with an ellipsis on the text's own
  box (`text-overflow` does nothing on a flex row) or wrap with
  `overflow-wrap: anywhere`.
- **Row actions are quiet buttons, not text links.** A link that
  does something (Download, Show in Files) takes
  `buttonStyles.button + buttonStyles.quiet` and an icon. In a file row
  Download, Share and the menu are icons alone, with a hidden name that
  says what and to which ("Download notes.txt"); the rest is in the menu,
  in words.
- **The name opens the thing.** A folder in place, a file in the viewer
  (`components/viewer/viewer.tsx`), the same one from Files, Photos,
  albums, Search and Home. In Files, where there is room for a preview, the
  first press shows it there and the second opens it. Underlined text is for
  links inside a sentence.
- **Choosing a view is a segmented control** —
  `components/ui/segmented.module.css` (`.group`, `button.option`). Plain
  words, the chosen one underlined; a filled button would read as an action.
  Photos' views, Search/Ask and list/grid all use it.
- **Every page starts with `PageHeader`**: title, at most one sentence,
  and the page's actions on the right. One primary button per page.
- **Settings, Shared links and other subjects are `Panel`s**
  (`components/settings/panel.tsx`): title, one sentence, then rows and
  controls, under a heavy line. A panel is not a box, and never holds another.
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
  film, then short lists of folders and of what is shared now.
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
