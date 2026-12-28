#!/bin/sh
# Collects the programs with the parts of Qt they need. Run by build.sh, inside its container.
set -eu
to=$1
plugins=$(qtpaths6 --plugin-dir 2>/dev/null || qmake6 -query QT_INSTALL_PLUGINS)
mkdir -p "$to/usr/bin" "$to/usr/lib" "$to/usr/plugins"
cp target/release/traytya window/build/traytya-window "$to/usr/bin/"
for d in platforms platformthemes imageformats iconengines xcbglintegrations wayland-shell-integration wayland-decoration-client wayland-graphics-integration-client tls; do
    [ ! -d "$plugins/$d" ] || cp -r "$plugins/$d" "$to/usr/plugins/"
done
# The GTK theme part would need all of GTK.
rm -f "$to"/usr/plugins/platformthemes/libqgtk3.so
rm -f "$to"/usr/plugins/platforms/libqvnc.so "$to"/usr/plugins/platforms/libqlinuxfb.so "$to"/usr/plugins/platforms/libqeglfs.so "$to"/usr/plugins/platforms/libqvkkhrdisplay.so "$to"/usr/plugins/platforms/libqminimal*.so

# These have to come from the computer it runs on: they belong to its C library, graphics driver or fonts.
own='^(ld-linux.*|lib(c|m|dl|rt|pthread|resolv|stdc\+\+|gcc_s|GL|EGL|GLX|GLdispatch|drm|gbm|X11|X11-xcb|xcb|fontconfig|freetype|expat|z|com_err|harfbuzz|fribidi|asound|gpg-error|p11-kit|wayland-client))\.so'
find "$to" -type f \( -name '*.so' -o -path '*/bin/*' \) -exec ldd {} + | awk '$2=="=>" && $3 ~ /^\// {print $3}' | sort -u | while read -r lib; do
    basename "$lib" | grep -qE "$own" || cp -L "$lib" "$to/usr/lib/"
done
find "$to/usr/lib" "$to/usr/plugins" -name '*.so*' -type f | while read -r f; do
    patchelf --set-rpath "\$ORIGIN:\$ORIGIN/$(realpath --relative-to="$(dirname "$f")" "$to/usr/lib")" "$f"
done
patchelf --set-rpath '$ORIGIN/../lib' "$to/usr/bin/traytya-window"
strip "$to"/usr/bin/*
printf '[Paths]\nPrefix = ..\nPlugins = plugins\n' >"$to/usr/bin/qt.conf"

cp packaging/traytya.desktop "$to/"
cp assets/traytya-256.png "$to/traytya.png"
ln -s traytya.png "$to/.DirIcon"
cat >"$to/AppRun" <<'RUN'
#!/bin/sh
# Without arguments it is the window; with one, such as `list` or `mcp`, it is the command line.
here=$(dirname "$(readlink -f "$0")")
case ${1:-} in
'' | --tray) exec "$here/usr/bin/traytya-window" "$@" ;;
*) exec "$here/usr/bin/traytya" "$@" ;;
esac
RUN
chmod +x "$to/AppRun"
