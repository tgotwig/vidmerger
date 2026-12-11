#!/bin/sh
# Usage: apk-package.sh <TAG>
# Builds the APK package of <TAG> from scripts/APKBUILD into target/apk/alpine/<arch>/.
# Runs as root in an alpine container. The source is the archive of the tag on GitHub,
# so the package has the released code, even when this runs from a newer commit.
# The package is signed with a throwaway key: apk checks it against the checksum in the
# signed APKINDEX of scripts/apk-repo.sh, so this job needs no secret.
set -eu

tag=${1:?usage: apk-package.sh <TAG>}
arch=$(apk --print-arch)
out="$PWD/target/apk/alpine/$arch"
# The folder name is the package name, and the builder user below has to be able to enter it
tmp=$(mktemp -d) && chmod 755 "$tmp"
work="$tmp/vidmerger"

apk add --quiet alpine-sdk
mkdir -p "$work"
sed -e "s/^pkgver=.*/pkgver=$tag/" -e "s/^pkgrel=.*/pkgrel=0/" scripts/APKBUILD > "$work/APKBUILD"

# abuild refuses to run as root, and -r installs the build dependencies as a member of the abuild group
id builder > /dev/null 2>&1 || adduser -D builder
addgroup builder abuild
chown -R builder "$work"
# Both folders are set, because abuild 3.18 moved them (to ~/.config/abuild and ~/.local/share/abuild)
userdir=/home/builder/.abuild
packages=/home/builder/packages
su builder -c "ABUILD_USERDIR=$userdir abuild-keygen -a -n > /dev/null 2>&1"
# abuild -r ends by indexing its own packages, which only works when the throwaway key is trusted
cp "$userdir"/*.rsa.pub /etc/apk/keys/
# abuild checksum downloads the source and writes its sha512 into the APKBUILD, abuild -r then checks it
su builder -c "cd '$work' && export ABUILD_USERDIR=$userdir && abuild checksum && abuild -r -P $packages"

mkdir -p "$out"
find "$packages" -name "vidmerger-$tag-r*.apk" -exec cp {} "$out/" \;
ls "$out"
