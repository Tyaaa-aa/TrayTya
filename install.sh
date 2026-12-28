#!/bin/sh
# Builds TrayTya and puts it in ~/.local, or in $PREFIX when that is set. Can be run again to update.
set -eu
cd "$(dirname "$0")"

PREFIX=${PREFIX:-$HOME/.local}
bin=$PREFIX/bin
apps=$PREFIX/share/applications
icons=$PREFIX/share/icons/hicolor

die() {
    printf '%s\n' "$@" >&2
    exit 1
}

case $PREFIX in
/*) ;;
*) die "PREFIX has to be a full path, and it is $PREFIX" ;;
esac
case $PREFIX in
*[\"\'\`\$\\%]*) die "PREFIX has characters that a menu entry can't hold: $PREFIX" ;;
esac

# --- What it needs
missing=
need() { missing="$missing
  $1"; }

if command -v cargo >/dev/null; then
    version=$(cargo --version | cut -d' ' -f2)
    minor=$(echo "$version" | cut -d. -f2)
    if [ "${version%%.*}" -eq 1 ] && [ "$minor" -lt 89 ]; then
        need "Rust 1.89 or newer (this is $version)"
    fi
else
    need "cargo (Rust 1.89 or newer)"
fi
if [ -f window/CMakeLists.txt ]; then
    command -v cmake >/dev/null || need "cmake"
    command -v "${CXX:-c++}" >/dev/null || command -v g++ >/dev/null || command -v clang++ >/dev/null || need "a C++ compiler"
fi
command -v cc >/dev/null || command -v gcc >/dev/null || command -v clang >/dev/null || need "a C compiler (Rust links with it)"

hints() {
    cat >&2 <<'HINTS'

Packages that have all of it:
  Arch           sudo pacman -S --needed rust cmake gcc qt6-base qt6-svg
  Fedora         sudo dnf install cargo cmake gcc-c++ qt6-qtbase-devel qt6-qtsvg-devel
  Debian/Ubuntu  sudo apt install cargo cmake g++ qt6-base-dev qt6-svg-dev
  openSUSE       sudo zypper install cargo cmake gcc-c++ qt6-base-devel qt6-svg-devel
If the Rust of your distribution is too old, get it from https://rustup.rs
HINTS
}
if [ -n "$missing" ]; then
    echo "Missing:$missing" >&2
    hints
    exit 1
fi

command -v systemctl >/dev/null || die "TrayTya needs systemd, and this computer does not have it."
[ -f /sys/fs/cgroup/cgroup.controllers ] || die "TrayTya needs systemd with cgroup v2, and this computer does not use that."
systemd=$(systemctl --version | sed -n '1s/^systemd \([0-9]*\).*/\1/p')
[ "${systemd:-0}" -ge 251 ] || die "TrayTya needs systemd 251 or newer (this is ${systemd:-unknown})."

# --- Build
if [ -f window/CMakeLists.txt ]; then
    # First, because it says at once when Qt is missing.
    if ! cmake -S window -B window/build -DCMAKE_BUILD_TYPE=Release; then
        echo "The window can't be built. It needs Qt 6.4 or newer with Widgets, Network and Svg." >&2
        hints
        exit 1
    fi
fi
cargo build --release --locked
if [ -f window/CMakeLists.txt ]; then
    cmake --build window/build -j
fi

# --- Install
# A copy next to the old one takes its name in one step, so a running program is never damaged.
new=
trap '[ -z "$new" ] || rm -f "$new"' EXIT
put() { # mode, from, to
    mkdir -p "$(dirname "$3")"
    new=$3.new$$
    cp "$2" "$new"
    chmod "$1" "$new"
    mv -f "$new" "$3"
    new=
}

put 755 "${CARGO_TARGET_DIR:-target}/release/traytya" "$bin/traytya"
if [ -f window/CMakeLists.txt ]; then
    put 755 window/build/traytya-window "$bin/traytya-window"
    if [ -f packaging/traytya.desktop ]; then
        case $bin in
        *' '*) exec="\"$bin/traytya-window\"" ;;
        *) exec=$bin/traytya-window ;;
        esac
        mkdir -p "$apps"
        new=$apps/traytya.desktop.new$$
        while IFS= read -r line; do
            case $line in
            Exec=*) printf 'Exec=%s\n' "$exec" ;;
            *) printf '%s\n' "$line" ;;
            esac
        done <packaging/traytya.desktop >"$new"
        chmod 644 "$new"
        mv -f "$new" "$apps/traytya.desktop"
        new=
    fi
fi
if [ -f assets/traytya.svg ]; then
    put 644 assets/traytya.svg "$icons/scalable/apps/traytya.svg"
fi
for f in assets/traytya-*.png; do
    [ -f "$f" ] || continue
    n=${f#assets/traytya-}
    n=${n%.png}
    case $n in
    *[!0-9]*) ;;
    *) put 644 "$f" "$icons/${n}x$n/apps/traytya.png" ;;
    esac
done
# Tells desktops to look for new icons.
[ ! -d "$icons" ] || touch "$icons"

echo
echo "TrayTya is installed in $bin."
case :$PATH: in
*:"$bin":*) ;;
*) echo "That folder is not in your PATH, so a terminal does not find traytya yet. Add it in your shell's settings." ;;
esac
[ ! -f "$bin/traytya-window" ] || echo "If its window was open, quit it and open it again. Servers keep running."
