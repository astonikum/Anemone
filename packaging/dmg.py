# Finder layout, in points. Run from the repository root via package-mac.sh.
import os

app = os.path.abspath("target/Anemone.app")
files = [app]
symlinks = {"Applications": "/Applications"}
format = "UDZO"
filesystem = "HFS+"
icon = os.path.join(app, "Contents/Resources/Anemone.icns")
background = os.path.abspath("target/icon-work/background.png")
window_rect = ((190, 160), (600, 360))
icon_locations = {"Anemone.app": (153, 174), "Applications": (447, 174)}
icon_size = 110
text_size = 14
show_status_bar = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
