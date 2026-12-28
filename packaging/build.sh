#!/bin/bash
# Builds a package from the last commit and puts it in dist/.
#   packaging/build.sh deb|rpm|appimage|arch
# Each is built in a clean container, so this needs Docker. appimage also needs appimagetool.
set -euo pipefail
cd "$(dirname "$0")/.."
kind=${1:-}
jobs=${JOBS:-$(nproc)}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p dist

# The container gets a copy of the last commit and one folder to put the result in.
contained() { # image, script
    git archive --format=tar HEAD >"$work/src.tar"
    mkdir "$work/out"
    docker run --rm --cpus "$jobs" -e "JOBS=$jobs" -e "OWNER=$(id -u):$(id -g)" -v "$work/src.tar:/src.tar:ro" -v "$work/out:/out" "$1" \
        bash -euc "mkdir /src; tar -xf /src.tar -C /src; cd /src; $2; chown \$OWNER /out/*"
    cp "$work"/out/* dist/
}
debian='export DEBIAN_FRONTEND=noninteractive
    apt-get update -q
    apt-get install -qy --no-install-recommends ca-certificates curl g++ cmake make file qt6-base-dev qt6-svg-dev'
build='cargo build --release --locked -j $JOBS
    cmake -S window -B window/build
    cmake --build window/build -j $JOBS'
pack() {
    echo "cmake -S packaging -B pkg -DENGINE=/src/target/release/traytya -DWINDOW=/src/window/build/traytya-window
    cd pkg; cpack -G $1; cp *.$2 /out/"
}

case $kind in
deb)
    contained debian:trixie "$debian rustup liblayershellqtinterface-dev dpkg-dev
        rustup toolchain install stable --profile minimal
        $build
        $(pack DEB deb)"
    ;;
rpm)
    contained fedora:latest "dnf install -qy cargo gcc-c++ cmake rpm-build qt6-qtbase-devel qt6-qtsvg-devel layer-shell-qt-devel
        $build
        $(pack RPM rpm)"
    ;;
appimage)
    # An older system on purpose: what is built there also runs on newer ones.
    contained debian:bookworm-slim "$debian qt6-wayland patchelf squashfs-tools
        curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
        . ~/.cargo/env
        $build
        sh packaging/appdir.sh /src/AppDir
        tar -cf /out/AppDir.tar -C /src AppDir"
    tar -xf dist/AppDir.tar -C "$work"
    rm dist/AppDir.tar
    version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
    ARCH=$(uname -m) appimagetool --no-appstream "$work/AppDir" "dist/TrayTya-$version-$(uname -m).AppImage"
    ;;
arch)
    # makepkg does not run as root, and it takes its source from a repository.
    contained archlinux:base-devel "pacman -Syu --noconfirm --needed --disable-sandbox git rust cmake qt6-base qt6-svg layer-shell-qt hicolor-icon-theme
        useradd -m builder
        cp packaging/arch/PKGBUILD /home/builder/
        chown -R builder /src /home/builder
        su builder -c 'git init -q && git add -A && git -c user.name=builder -c user.email=builder@localhost commit -qm source'
        su builder -c 'cd && TRAYTYA_GIT=git+file:///src CARGO_BUILD_JOBS=$jobs JOBS=$jobs makepkg'
        cp /home/builder/traytya-[0-9]*.pkg.tar.zst /out/"
    ;;
*)
    sed -n '2,4s/^# *//p' "$0"
    exit 1
    ;;
esac
