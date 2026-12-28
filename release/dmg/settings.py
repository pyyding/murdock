# dmgbuild's settings for Murdock's disk image: where everything stands, taken from the drawing
# (art.py) so the two cannot differ. `-D app=…` is the signed app.
import os
import sys

here = defines["here"]  # noqa: F821  dmgbuild runs this file with `defines` in it
sys.path.insert(0, here)
import art

app = defines["app"]  # noqa: F821
format = "ULFO"
filesystem = "HFS+"
files = [app]
symlinks = {"Applications": "/Applications"}
icon = os.path.join(here, "volume.icns")
# dmgbuild finds background@2x.png beside it and makes one picture of the two.
background = os.path.join(here, "background.png")
# A window's frame counts its title bar.
window_rect = ((200, 180), (art.WIDTH, art.HEIGHT + 28))
icon_locations = {os.path.basename(app): art.APP, "Applications": art.FOLDER}
icon_size = art.ICON
text_size = 13
default_view = "icon-view"
show_toolbar = show_sidebar = show_status_bar = show_tab_view = show_pathbar = False
arrange_by = None
