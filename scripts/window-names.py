#!/usr/bin/env python3
"""What the unseen window has to press, by the name a screen reader says, so a recipe or a script needs no
coordinates: those move with every change of the layout. `headless.sh names` and `headless.sh press NAME`.

  window-names.py PID WxH        every name on the window of PID, and where its middle is, in pixels
  window-names.py PID WxH NAME   the middle of NAME: its whole name, else how it begins

Only one thing may fit: where two do, they are listed and nothing is pressed.
It waits up to 10 seconds for NAME. Needs PyGObject and the AT-SPI introspection (Arch: python-gobject at-spi2-core).
"""

import sys
import time

WAIT = 10


def pick(things, name):
    """The places `name` can mean, of `[(name, place)]`: those named so, else those whose name begins so."""
    for fits in (name.__eq__, lambda said: said.startswith(name)):
        found = [thing for thing in things if fits(thing[0])]
        if found:
            return found
    return []


def names(node, atspi, inside):
    """Every named thing under `node` whose middle is in `inside`, (width, height)."""
    for i in range(node.get_child_count()):
        child = node.get_child_at_index(i)
        if child is None:
            continue
        said, part = child.get_name(), child.get_component_iface()
        if said and part and child.get_role() != atspi.Role.FRAME:
            at = part.get_extents(atspi.CoordType.WINDOW)
            x, y = at.x + at.width // 2, at.y + at.height // 2
            if at.width > 0 and at.height > 0 and 0 <= x < inside[0] and 0 <= y < inside[1]:
                yield said, (x, y)
        yield from names(child, atspi, inside)


def on_window(pid, size):
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Atspi, GLib

    # The app tells of its things in a newer way than the library reads by itself, and it says so for each.
    GLib.log_set_handler("atspi", GLib.LogLevelFlags.LEVEL_WARNING, lambda *_: None, None)
    Atspi.init()
    desktop = Atspi.get_desktop(0)
    try:
        apps = [desktop.get_child_at_index(i) for i in range(desktop.get_child_count())]
        return [thing for app in apps if app and app.get_process_id() == pid for thing in names(app, Atspi, size)]
    except GLib.Error:
        return []  # redrawn while it was read, and half of it could hide that two things fit: the next look has it all


def be_heard():
    """The app builds its tree only once somebody listens."""
    import gi

    gi.require_version("Atspi", "2.0")
    from gi.repository import Gio, GLib

    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    heard = GLib.Variant("(ssv)", ("org.a11y.Status", "IsEnabled", GLib.Variant("b", True)))
    to = ("org.a11y.Bus", "/org/a11y/bus", "org.freedesktop.DBus.Properties", "Set")
    bus.call_sync(*to, heard, None, Gio.DBusCallFlags.NONE, 5000, None)


def main(pid, size, name=None):
    try:
        be_heard()
    except (ImportError, ValueError) as missing:
        sys.exit(f"missing {missing} — pacman -S python-gobject at-spi2-core")
    except Exception as refused:
        sys.exit(f"no screen reader's bus to ask the window on: {refused}")
    until = time.time() + WAIT
    while True:
        things = on_window(pid, size)
        found = pick(things, name) if name is not None else things
        if found or time.time() > until:
            break
        time.sleep(0.2)
    if name is not None and len(found) == 1:
        return print(*found[0][1])
    if name is None and found:
        return print("\n".join(f"{x} {y}\t{said}" for said, (x, y) in found))
    why = f"{len(found)} things are named" if found else "nothing on the window is named"
    said = "\n".join(f"  {said}" for said, _ in found or things)
    sys.exit(f"{why} {name!r}:\n{said}" if name is not None else "the window says no names: its tree did not come")


if __name__ == "__main__":
    if len(sys.argv) not in (3, 4):
        sys.exit(__doc__)
    main(int(sys.argv[1]), tuple(map(int, sys.argv[2].split("x"))), *sys.argv[3:])
