"""Lets rosier draw its own title bar under the screenshots' XWayland.

gpui draws client-side decorations on X11 only when a compositor owns
_NET_WM_CM_S<root> and the window manager lists _GTK_FRAME_EXTENTS in
_NET_SUPPORTED. labwc's XWayland has neither, so rosier would wear labwc's
title bar in every screenshot instead of its own, as users see it on KDE,
GNOME, Windows and macOS. This claims both and then waits, holding the
selection, until it is killed.

Usage: x11-csd.py (with DISPLAY set). Needs python-xlib.
"""
import signal
from Xlib import X, Xatom, display

d = display.Display()
root = d.screen().root
owner = root.create_window(0, 0, 1, 1, 0, X.CopyFromParent)
# gpui names the selection after the root window's id, not the screen number.
for name in (f"_NET_WM_CM_S{root.id}", "_NET_WM_CM_S0"):
    owner.set_selection_owner(d.get_atom(name), X.CurrentTime)
supported = d.get_atom("_NET_SUPPORTED")
root.change_property(supported, Xatom.ATOM, 32, [d.get_atom("_GTK_FRAME_EXTENTS")], X.PropModeAppend)
d.sync()
print("ready", flush=True)
signal.pause()
