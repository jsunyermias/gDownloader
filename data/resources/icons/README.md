# Bundled symbolic icons

`gdl-*-symbolic.svg` come from GNOME's
[Icon Development Kit](https://gitlab.gnome.org/Teams/Design/icon-development-kit),
released under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
They were renamed (the `gdl-` prefix avoids clashes with the desktop's icon
theme), reduced to their default state, and three of the `gdl-status-*` icons are
tagged with the `success`, `warning` and `error` symbolic colours so GTK paints
them with the matching accent. `gdl-clipboard-off` and `gdl-premium-off` are the
kit's clipboard and star crossed out for this app, in the style of the kit's own
"off" icons. `gdl-prio-higher` and `gdl-prio-lower` have double arrows, drawn for
this app. `gdl-status-unknown` is
their circle with a question mark, and `gdl-globe` a plain globe, both also drawn for this app. `gdl-funnel` is the `funnel-outline` of an older version of the kit, taken
from [Icon Library](https://gitlab.gnome.org/World/design/icon-library) 0.0.22.

`io.github.jsunyermias.gjdownloader` is the icon of the program itself, not from the kit.
The extension of GNOME Shell has a copy of the symbolic one in `extension/icons/`.

Every other icon used by the app comes from the standard Adwaita symbolic set.
The mapping from JDownloader's icon keys lives in `src/gui/jd_icon.rs`.
