# Design system

The design lives in an [Artifact](https://claude.ai/artifact/DEgeEVcX5r3XxxrfS8CY6z). Visual changes
start there, and the live page is read before writing code. This page holds what the code needs.

## Rules

- Colors only from `cx.palette()`, and the ones of the formats from `theme/formats.rs`. The themes come
  from telaio; **Graphite** is the default one.
- Sizes only from `telaio_ui::metrics` and `theme/metrics.rs`.
- Every control has a hover and an active state, and every region that can overflow scrolls.

## Screens

| Screen | View |
| --- | --- |
| Nothing open | `views/opening.rs` |
| Archive: header, notices, table, action bar | `views/{header,table,action_bar}.rs` |
| New archive: what goes in, and the format beside | `views/compose.rs` |
| Small window of the file managers | `views/small.rs` |

The action bar is always the same strip: where to extract, the progress, how it ended, or the changes
that are not saved.

## States of a row

| State | Mark |
| --- | --- |
| Added | green label |
| Renamed | blue label |
| To be removed | red label, and the name crossed out |
| Damaged | red label |
| Blocked, because its path leaves the folder | amber label |
| Extracted | green check |

## Narrow window

Under 760 pixels the table leaves out the compressed size and the date, and the buttons of the header
keep only their icon. Under 860 the search is a button. The small window is 460 wide and as tall as what
it shows.

## Progress

`ProgressBar` grows along its parent, so it goes inside a row. In a column it has no height.

## Icon

A bale tied with a rope on a berry tile (`packaging/icons/fardo.svg`), with a simpler drawing for the
small sizes. The PNG files and `fardo.ico` come from them.
