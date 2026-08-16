# Optional SDL X11 input injection support is unused by Lantern. Keeping it
# disabled avoids making XTest headers a prerequisite for a Wayland game while
# retaining SDL's ordinary X11 window/input backend.
set(SDL_X11_XTEST OFF CACHE BOOL "Lantern does not use XTest input injection" FORCE)
