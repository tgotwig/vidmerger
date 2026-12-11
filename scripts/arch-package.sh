#!/bin/sh
# Usage: arch-package.sh <TAG>
# Builds the pacman package of <TAG> from scripts/PKGBUILD into target/arch/.
# Runs as root in an archlinux:base-devel container. The source is the archive of the tag on GitHub,
# so the package has the released code, even when this runs from a newer commit.
set -eu

tag=${1:?usage: arch-package.sh <TAG>}
out="$PWD/target/arch"
work=$(mktemp -d)

# Downloaded on its own first: in a pipe, a failed download would give the checksum of nothing.
# The name is the one in the PKGBUILD's source=, so makepkg uses this file and checks it.
curl -fsSL -o "$work/vidmerger-$tag.tar.gz" "https://github.com/tgotwig/vidmerger/archive/refs/tags/$tag.tar.gz"
sha=$(sha256sum "$work/vidmerger-$tag.tar.gz" | cut -d' ' -f1)
sed -e "s/^pkgver=.*/pkgver=$tag/" \
  -e "s/^pkgrel=.*/pkgrel=1/" \
  -e "s/^sha256sums=.*/sha256sums=('$sha')/" \
  scripts/PKGBUILD > "$work/PKGBUILD"

# makepkg refuses to run as root, and -s installs the build dependencies with sudo
id builder > /dev/null 2>&1 || useradd -m builder
echo "builder ALL=(ALL) NOPASSWD: ALL" > /etc/sudoers.d/builder
chown -R builder "$work"
su builder -c "cd '$work' && makepkg -s --noconfirm"

mkdir -p "$out"
cp "$work"/vidmerger-"$tag"-*.pkg.tar.zst "$out/"
ls "$out"
