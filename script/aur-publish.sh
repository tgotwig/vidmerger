#!/bin/sh
# Usage: aur-publish.sh <TAG>
# Pushes aur/PKGBUILD for <TAG> with its .SRCINFO to the AUR package `vidmerger`.
# Runs as root in an archlinux:base-devel container. AUR_VIDMERGER_SECRET must hold the private SSH
# key that is registered in the AUR account. Skips when the AUR already has <TAG> or a newer version.
set -eu

tag=${1:?usage: aur-publish.sh <TAG>}
: "${AUR_VIDMERGER_SECRET:?AUR_VIDMERGER_SECRET is not set}"

pacman -Sy --noconfirm --needed git openssh > /dev/null

mkdir -p "$HOME/.ssh"
chmod 700 "$HOME/.ssh"
printf '%s\n' "$AUR_VIDMERGER_SECRET" > "$HOME/.ssh/aur"
chmod 600 "$HOME/.ssh/aur"
# Pinned host key with the fingerprint SHA256:RFzBCUItH9LZS0cKB5UE6ceAYhBD5C8GeOBip8Z11+4 from https://aur.archlinux.org
echo "aur.archlinux.org ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEuBKrPzbawxA/k2g6NcyV5jmqwJ2s+zpgZGZ7tpLIcN" > "$HOME/.ssh/known_hosts"
export GIT_SSH_COMMAND="ssh -i $HOME/.ssh/aur -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes"

work=$(mktemp -d)
# A new package starts as an empty repository, which git clones with a warning
git clone ssh://aur@aur.archlinux.org/vidmerger.git "$work/aur"
current=$(sed -n 's/^pkgver=//p' "$work/aur/PKGBUILD" 2> /dev/null || true)
if [ -n "$current" ] && [ "$(vercmp "$current" "$tag")" -ge 0 ]; then
  echo "AUR already has $current, which is not older than $tag, skipping"
  exit 0
fi

# Downloaded on its own first: in a pipe, a failed download would give the checksum of nothing
archive="$work/$tag.tar.gz"
curl -fsSL -o "$archive" "https://github.com/tgotwig/vidmerger/archive/refs/tags/$tag.tar.gz"
sha=$(sha256sum "$archive" | cut -d' ' -f1)
sed -e "s/^pkgver=.*/pkgver=$tag/" \
  -e "s/^pkgrel=.*/pkgrel=1/" \
  -e "s/^sha256sums=.*/sha256sums=('$sha')/" \
  aur/PKGBUILD > "$work/aur/PKGBUILD"

# makepkg refuses to run as root, so a separate user writes the .SRCINFO in its own folder
id builder > /dev/null 2>&1 || useradd -m builder
srcinfo_dir=$(mktemp -d)
cp "$work/aur/PKGBUILD" "$srcinfo_dir/"
chown -R builder "$srcinfo_dir"
su builder -c "cd '$srcinfo_dir' && makepkg --printsrcinfo" > "$work/aur/.SRCINFO"

cd "$work/aur"
git config user.name "Thomas Gotwig"
git config user.email "thomas@tgotwig.dev"
git add PKGBUILD .SRCINFO
git commit -m "Update to $tag"
git push origin HEAD:master
echo "AUR package vidmerger is now at $tag"
