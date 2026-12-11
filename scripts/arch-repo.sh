#!/bin/sh
# Builds a signed pacman repository in <SITE_DIR>/arch/x86_64 from the .pkg.tar.zst files there.
# Needs gpg with exactly one secret key, which signs the packages and the database, and repo-add.
# repo-add only exists on Arch, so on other systems (like the Ubuntu runner) it runs with docker
# in an archlinux:base container.
# Result:
#   arch/x86_64/vidmerger.db (+ .sig), vidmerger.files and a .sig next to each package
#   vidmerger.asc (public key for pacman-key --add)
set -eu

site=${1:?usage: arch-repo.sh <SITE_DIR>}
cd "$site/arch/x86_64"

fpr=$(gpg --batch --list-secret-keys --with-colons | awk -F: '/^fpr/ {print $10; exit}')
if [ -z "$fpr" ]; then
  echo "No secret GPG key found to sign the repository" >&2
  exit 1
fi

# pacman needs a signature for every package (SigLevel "Required" by default)
for pkg in vidmerger-*.pkg.tar.zst; do
  [ -f "$pkg.sig" ] || gpg --batch --yes --local-user "$fpr" --detach-sign -o "$pkg.sig" "$pkg"
done

# The database lists only the newest package. Older package files stay for downgrades by hand.
newest=$(ls vidmerger-*.pkg.tar.zst | sort -V | tail -n 1)
rm -f vidmerger.db* vidmerger.files*
if command -v repo-add > /dev/null; then
  repo-add --quiet vidmerger.db.tar.gz "$newest"
else
  docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/repo" -w /repo archlinux:base \
    repo-add --quiet vidmerger.db.tar.gz "$newest"
fi
# repo-add makes vidmerger.db and vidmerger.files links to the .tar.gz files, GitHub Pages needs real files
for name in vidmerger.db vidmerger.files; do
  cp --remove-destination "$name.tar.gz" "$name"
done
for db in vidmerger.db vidmerger.db.tar.gz; do
  gpg --batch --yes --local-user "$fpr" --detach-sign -o "$db.sig" "$db"
done

gpg --batch --armor --export "$fpr" > "$site/vidmerger.asc"
echo "pacman repository in $site/arch/x86_64 has $newest and is signed with $fpr"
