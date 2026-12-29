#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes schemes.css: the colors of the panels when they aren't those of the desktop.

GNOME Shell has a single style for everything, so the colors that its other one gives to what the
panels are made of are taken from its theme, along with those of the extension itself, and only
apply inside of them. To be run when stylesheet.css, light.css or the theme of GNOME Shell change.
"""
import re
import subprocess
from pathlib import Path

HERE = Path(__file__).parent
THEME = "/usr/share/gnome-shell/gnome-shell-theme.gresource"
COLORS = {"color", "background-color", "border", "border-color", "box-shadow", "selected-color"}
# What the panels are made of
USED = set("""popup-menu quick-toggle-menu popup-menu-content popup-menu-item popup-separator-menu-item
    popup-separator-menu-item-separator button default modal-dialog StLabel hint-text StEntry StScrollBar StButton vhandle hhandle""".split())


def rules(text):
    text = re.sub(r"/\*.*?\*/|@import[^;]*;", "", text, flags=re.S)
    for selectors, body in re.findall(r"([^{}]+)\{([^{}]*)\}", text):
        pairs = (each.split(":", 1) for each in body.split(";") if ":" in each)
        colors = {name.strip(): " ".join(value.split()) for name, value in pairs if name.strip() in COLORS}
        yield [" ".join(each.split()) for each in selectors.split(",")], colors


def is_used(selector):
    names = set(re.findall(r"[A-Za-z][\w-]*", re.sub(r":[\w-]+", "", selector)))
    return bool(names) and names <= USED


def scheme(name):
    path = f"/org/gnome/shell/theme/gnome-shell-{name}.css"
    shell = subprocess.run(["gresource", "extract", THEME, path], check=True, capture_output=True, text=True).stdout
    root = f".gjdownloader-{name}"
    text = "#222226" if name == "light" else "#ffffff"
    yield f"{root} {{ color: {text}; }}"
    for selectors, colors in rules(shell):
        scoped = []
        for each in filter(is_used, selectors):
            scoped.append(f"{root} {each}")
            if each == ".popup-menu-content":
                scoped.append(root + each)
        if scoped and colors:
            yield f"{', '.join(scoped)} {{ {' '.join(f'{key}: {value};' for key, value in colors.items())} }}"
    # Repeated, to go before those of the shell whatever they depend on
    own = (HERE / "stylesheet.css").read_text() + (HERE / "light.css").read_text() * (name == "light")
    for selectors, colors in rules(own):
        if colors and not selectors[0].startswith("#panel"):
            scoped = ", ".join(f"{root * 4} {each}" for each in selectors)
            yield f"{scoped} {{ {' '.join(f'{key}: {value};' for key, value in colors.items())} }}"


lines = ["/* Written by make-schemes.py: don't change it here. */"]
for name in ("light", "dark"):
    lines += ["", *scheme(name)]
(HERE / "schemes.css").write_text("\n".join(lines) + "\n")
