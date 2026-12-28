#!/bin/sh
# Removes what install.sh installed. Use the same PREFIX, if you set one. The list of servers stays.
set -eu

PREFIX=${PREFIX:-$HOME/.local}
config=${XDG_CONFIG_HOME:-$HOME/.config}
icons=$PREFIX/share/icons/hicolor

gone() {
    for f in "$@"; do
        if [ -e "$f" ] || [ -L "$f" ]; then
            rm -f "$f"
            echo "removed $f"
        fi
    done
}

gone "$PREFIX/bin/traytya" "$PREFIX/bin/traytya-window" "$PREFIX/share/applications/traytya.desktop"
gone "$icons/scalable/apps/traytya.svg" "$icons"/*x*/apps/traytya.png
gone "$config/autostart/traytya-servers.desktop" "$config/autostart/traytya-window.desktop"

echo
echo "Your list of servers and its settings are still in $config/traytya. Delete that folder if you don't want them any more."
if command -v systemctl >/dev/null; then
    left=$(systemctl --user list-units --plain --no-legend 'traytya-*' 2>/dev/null | cut -d' ' -f1)
    if [ -n "$left" ]; then
        echo "These servers are still running. Each can be stopped with: systemctl --user stop NAME"
        echo "$left"
    fi
fi
