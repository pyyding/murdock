---
title: "Reach: what a change touches, also in your other repos"
nav: Reach
description: See which routes, jobs and screens a change touches, let your local reviewer agent check the repositories that call them, and write your own guardrails.
section: agents
order: 3
covers:
  - "docs/code-intelligence.md#what-reach-is-for"
  - "docs/code-intelligence.md#door-states"
  - "docs/code-intelligence.md#when-a-door-is-missing"
  - crates/desktop/src/reach/map.md
  - crates/desktop/src/reach/check.md
---

Reach answers two questions about a change. Which routes, jobs and screens does it touch? And what in your other repositories calls them?

Murdock answers the first one itself, from the code of one repository. For the second, your agent makes a map of your repositories once. Any agent can then follow it to the code that calls you.

## Give it to your local reviewer

The agent that reviews on your computer sees the diff. With Reach it also sees where the change is felt. [Map your repositories](#set-it-up) once, then:

```prompt Review with Reach
Review this branch against main.

1. Run `murdock intel entrypoints main...HEAD` and read the code of each route, job and screen it lists.
2. Follow ~/murdock-map/check.md: does this branch break another of our apps?
3. For each app say yes, no or could not tell, with the lines you read.
```

An example with two small repositories: `orders` is an API and `shop` is an app that calls it. A branch in `orders` renames the route `/open-orders` to `/active-orders` and edits a function that adds up totals. Step 1 lists this:

```text
also reached  (a door here is untouched: it calls into what changed), nearest first
  GET /orders/:id                                                   src/routes.ts:12
      calls              withTotal  src/total.ts:3
  POST /orders                                                      src/routes.ts:16
      calls              withTotal  src/total.ts:3

intended  (the change edits the handler, or a type its signature carries), nearest first
  GET /active-orders                                                src/routes.ts:7  new
  GET /open-orders  (removed)                                       src/routes.ts:7  removed
```

A door is a way into the program: a route, a job, a screen. Two routes nobody edited are there because they call the function that changed. `shop` is not: this command reads one repository. Step 2 finds it, in an agent's words:

```text
shop: yes. GET /api/v2/open-orders is gone, and shop still asks for it.
  src/OpenOrders.tsx:5   const orders = get<Order[]>('open-orders');
  The API answers 404, get() throws, and the list of open orders does not load.
```

A pull request number works in place of `main...HEAD`. A branch name alone means its last commit.

## Write a guardrail

`--json` gives a script the same list. This one stops when a change reaches a route you named. It needs `jq`.

```sh
#!/bin/sh
# Stops when a change reaches a route our other apps call.
set -e
routes='^GET /(open-orders|orders/:id)( |$)'
reach=$(murdock intel entrypoints "${1:-main...HEAD}" --json)

hit=$(echo "$reach" | jq -r --arg r "$routes" \
  '.doors[] | select(.label | test($r)) | "\(.state)  \(.label)  \(.path):\(.line)"')
if [ -n "$hit" ]; then
  printf 'Our other apps call these. Check them first:\n%s\n' "$hit"
  exit 1
fi

if echo "$reach" | jq -e '.truncated or .frameworks == []
  or .unread != [] or .limits != []' >/dev/null; then
  echo 'Reach could not read all of this change, so look yourself.'
  exit 2
fi
```

On the same branch it exits 1:

```text
Our other apps call these. Check them first:
reached  GET /orders/:id  src/routes.ts:11
removed  GET /open-orders  (removed)  src/routes.ts:7
```

The `murdock` command itself exits 0 whatever it finds, so the script decides. Reach can miss a route. A stop is a reason to look, and no stop is no proof that nothing broke.

## Set it up

**One repository.** Reach knows a route by a framework pack. `murdock frameworks` shows the packs Murdock has, such as Express, NestJS, Spring and React Navigation, and which apply here. If yours is missing, or a route is, have your agent teach it:

```prompt Teach Reach this repository
Run `murdock reach teach` here and follow it. Show me which routes it finds before and after.
```

What it writes stays in this clone's `.git` folder until you ask to share it with your team.

**A folder of repositories.** Start your agent in the folder that holds the clones:

```prompt Map my repositories
Run `murdock reach map` here and follow it. Change nothing in the repositories.
```

The command lists the repositories, up to three folders down, and writes `check.md`: how an agent answers whether a commit broke another app. Your agent reads the code and writes `map.md` beside it: who serves what, who calls whom, and how to search for a call. Both are in `~/murdock-map`, outside every repository. A teammate can use a copy of that folder with their own clones.

## What it does not do

- Murdock does not look for callers in your other repositories itself. The agent does, with the map, and it can be wrong.
- It compares no contracts. It says that a route is new, removed, edited or reached, never that it still answers the same.
- It reads the code and never runs it. A call it cannot follow is left out.
- A route is shown as its pack reads it. Above, `/api/v2` is missing because Express gets it in another file.
- The map gets old. The agent is told to trust the code over it. Run `murdock reach map` again to have it corrected.
- It is not in the app's window. Reach is these commands only.
