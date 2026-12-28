# Design review: Murdock, A against B

You are a senior product designer comparing two versions of the same screens of a native
desktop app. This is a read-only review: do not edit files, run the app or open a browser.
**Open every file listed under Files before you answer.**

Murdock is a local review and stacked-pull-request tool for developers. It is deliberately quiet:
a cool grey chrome, near-black text, one indigo accent, colour only where it means a state. Do
not judge the style; judge which version carries it out better: type, spacing, alignment,
hierarchy, states, use of the screen. Pictures are at 1× (a pixel is a point on a Mac). A size named `mbp14-tall` is the 14" width
drawn 3000 px tall, so a page that scrolls shows all of it: judge what is below the first
screenful there, not its height or the empty space under a short page.

The app's own rules:

> {{DESIGN}}

Each picture is one scene at one size and theme, version **A on the left, B on the right**. A
**red outline marks the only region where the two differ**, drawn on both; outside it the pixels
are identical, so do not report differences there. A picture with no outline is the same in
both. Neither side is the old one by rule.

## Scenes

{{SCENES}}

## Files

Paths are relative to the folder this brief is in.

{{FILES}}

## What to answer

For every scene and every check below, answer `"A"`, `"B"` or `"same"`: which version does
better on that check across both sizes and themes. Answer `"same"` when the difference does not
touch that check — most checks will be "same" for a small change. Then `"overall"`: which
version you would ship, `"A"`, `"B"` or `"same"`.

{{CHECKS}}

Then, in a sentence or two, what the difference is and whether it introduced anything worse.

## Reply format

End with exactly one fenced `json` block:

```json
{{JSON}}
```
