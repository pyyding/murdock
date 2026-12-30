#!/usr/bin/env python3
"""The host of the made-up foghorn-sync.

  foghorn-host.py seed FILE    its pull requests, comments and builds, for MURDOCK_FAKE_SEED
  foghorn-host.py names FILE   what was written there since, under Noora's name and at a date of the story
"""

import json
import sys

ME = "Noora Halonen"
MART, TOMASZ = "Märt Kask", "Tomasz Zieliński"
FILTER = "debounce-cleat-disconnects"


def person(name, approved=False, changes=False):
    known = {"approved": approved, "changes_requested": changes, "asked_again": False, "is_me": name == ME, "avatar": None}
    return {"id": name.split()[0].lower(), "name": name, **known}


def build(name, at, state="Passed", said=None, link=None):
    links = [{"url": f"https://{link}.example.invalid", "title": link}] if link else []
    url = f"https://ci.example.invalid/{name.replace(' ', '-')}"
    return {"name": name, "state": state, "url": url, "description": said, "updated_on": at, "links": links}


def pr(branch, title, at, **more):
    return {"branch": branch, "title": title, "at": at, **more}


def say(branch, author, at, body, line=None, **more):
    path = "internal/cleat/reed.go"
    return {"branch": branch, "author": author, "at": at, "body": body, **more} | (
        {"inline": {"path": path, "to": line, "from": None}} if line else {}
    )


def ring_line():
    from pathlib import Path

    reed = Path(__file__).with_name("foghorn-sync") / "142/internal/cleat/reed.go"
    return next(n for n, text in enumerate(reed.read_text().split("\n"), 1) if "ring  [8]uint64" in text)


def seed():
    # The pull requests before this story: a script sends the ferries' timetable every week, so it is number 142.
    prs = [
        pr(f"ferries-{n:03}", f"Ferry timetable, week {(n + 8) % 52 + 1}", f"202{4 + (n + 8) // 52}-01-05T06:00:00+00:00",
           author=TOMASZ, state="Merged")
        for n in range(1, 139)
    ]
    prs += [
        pr("redraw-one-row", "Redraw only the berth that changed", "2026-11-16T13:20:00+00:00", author=TOMASZ,
           reviewers=[person(ME), person(MART, approved=True)], builds=[build("test", "2026-11-16T13:24:00+00:00")]),
        pr("receiver-hex", "Read the cleats' receiver without an allocation", "2026-11-10T09:00:00+00:00", author=MART,
           state="Merged"),
        pr("poll-twice", "Ask the receiver twice before a berth goes vacant", "2026-11-12T09:00:00+00:00", state="Declined"),
        pr(FILTER, "Debounce phantom cleat disconnects during heavy harbor swell", "2026-11-18T09:20:00+00:00",
           reviewers=[person(MART, approved=True), person(TOMASZ)],
           builds=[
               build("test", "2026-11-18T09:24:00+00:00"),
               build("vet", "2026-11-18T09:23:00+00:00"),
               build("spare Pi in the shed", "2026-11-18T09:31:00+00:00", link="shed-pi-2"),
           ]),
        pr("count-slack-lines", "Count the slack lines the filter held back", "2026-11-18T10:05:00+00:00", into=FILTER,
           description="A reed switch that is about to fail opens and closes all night. The log now says once a day how "
           "often each cleat did.",
           reviewers=[person(MART)], builds=[build("test", "2026-11-18T10:09:00+00:00")]),
        pr("ais-checksum", "Drop AIS sentences with a wrong checksum", "2026-11-17T15:40:00+00:00", draft=True,
           description="Rain on the antenna turns some sentences to noise, and one of them moved a yacht to Finland.",
           builds=[build("test", "2026-11-17T15:44:00+00:00", "Failed")]),
    ]
    comments = [
        say(FILTER, MART, "2026-11-18T09:52:00+00:00",
            "Two words would hold the 12 seconds. Why eight?", ring_line()),
        say(FILTER, ME, "2026-11-18T10:01:00+00:00",
            "For the log. 51 seconds show the wake that came before, and it is still one cache line.", ring_line(), reply_to=1),
        say(FILTER, TOMASZ, "2026-11-18T10:20:00+00:00",
            "Pilvi hung slack for 9 seconds in the replay. I tried 9 s and she drops off the board, at 9.1 s she stays. "
            "12 leaves enough room for me."),
        say(FILTER, MART, "2026-11-18T10:32:00+00:00", "0 allocs/op on the spare Pi. Approved."),
        say("redraw-one-row", MART, "2026-11-16T14:02:00+00:00", "Looks right on the bench panel."),
    ]
    return {"alone": True, "prs": prs, "comments": comments}


def names(kept):
    for one in kept["prs"] + kept["comments"]:
        if one["author_is_me"]:
            one["author"] = ME
    for comment in kept["comments"]:
        if comment["author"] == ME:
            comment["author_is_me"] = True
        if "HTML artifact `" in comment["body"]:
            comment["created_on"] = "2026-11-18T09:35:00+00:00"
    for one in kept["prs"]:
        one["updated_on"] = one["created_on"]
    return kept


do, file = sys.argv[1:]
said = seed() if do == "seed" else names(json.load(open(file)))
json.dump(said, open(file, "w"), ensure_ascii=False, indent=1)
