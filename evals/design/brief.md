# Design review: Murdock

You are a senior product designer reviewing a native desktop app from pictures. This is a
read-only review: do not edit files, run the app or open a browser. **Open every file listed
under Files before you answer** — all of them, at both sizes and in both themes; a review that
skipped one is discarded. Say at the top how many you opened.

Murdock is a local review and stacked-pull-request tool for developers. It is deliberately quiet:
a cool grey chrome, near-black text, one indigo accent, and colour only where it means a state.
**Do not review the style** — do not ask for a different palette, font, brand or more decoration.
Review whether the design it already has is carried out well: type, spacing, alignment,
hierarchy, states, and use of the screen. The pictures are drawn at 1× (points), so a pixel in
the picture is a point on a Mac.

The app's own rules, which the pictures should follow:

> {{DESIGN}}

A size named `mbp14-tall` is the 14" width drawn 3000 px tall, so a page that scrolls shows all
of it: judge what is below the first screenful there, not its height or the empty space under a
short page. The data is sample data. Do not judge its wording; do judge how the app lays it out.

## Scenes

{{SCENES}}

## Files

Paths are relative to the folder this brief is in.

{{FILES}}

## What to answer

For **every scene**, answer each check with `true` (it holds) or `false` (it does not), judged
across both sizes and both themes. A check fails if it fails anywhere in the scene. Be strict:
"mostly" is `false`.

{{CHECKS}}

Then list the **five fixes** that would improve the design most, most important first. Each names
the scene, the size and theme where it shows, what is wrong — with measurements in pixels where
you can read them off the picture — and the change you would make. "The selected primary button's
label is white on a white fill, unreadable; give it the accent fill at 70 %" is useful; "improve
contrast" is not.

## Reply format

Write your review as short prose and lists, then end with exactly one fenced `json` block with
every scene id and every check id:

```json
{{JSON}}
```
