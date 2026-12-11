#!/bin/sh
# Builds a signed APT repository in <SITE_DIR> from the .deb files in <SITE_DIR>/pool/main.
# Needs apt-ftparchive (package apt-utils) and gpg with exactly one secret key, which signs the repository.
# Result:
#   dists/stable/main/binary-{amd64,arm64}/Packages(.gz)
#   dists/stable/{Release,InRelease,Release.gpg}
#   vidmerger.sources (deb822 source for /etc/apt/sources.list.d/, with the public key inside)
set -eu

site=${1:?usage: apt-repo.sh <SITE_DIR>}
cd "$site"

fpr=$(gpg --batch --list-secret-keys --with-colons | awk -F: '/^fpr/ {print $10; exit}')
if [ -z "$fpr" ]; then
  echo "No secret GPG key found to sign the repository" >&2
  exit 1
fi

dist=dists/stable
rm -rf "$dist"
for arch in amd64 arm64; do
  dir="$dist/main/binary-$arch"
  mkdir -p "$dir"
  apt-ftparchive --arch "$arch" packages pool/main > "$dir/Packages"
  gzip -9 -k -n "$dir/Packages"
done

release=$(mktemp)
apt-ftparchive \
  -o APT::FTPArchive::Release::Origin=vidmerger \
  -o APT::FTPArchive::Release::Label=vidmerger \
  -o APT::FTPArchive::Release::Suite=stable \
  -o APT::FTPArchive::Release::Codename=stable \
  -o APT::FTPArchive::Release::Architectures="amd64 arm64" \
  -o APT::FTPArchive::Release::Components=main \
  -o APT::FTPArchive::Release::Description="vidmerger from https://github.com/tgotwig/vidmerger" \
  release "$dist" > "$release"
mv "$release" "$dist/Release"
chmod 644 "$dist/Release"

gpg --batch --yes --local-user "$fpr" --clearsign -o "$dist/InRelease" "$dist/Release"
gpg --batch --yes --local-user "$fpr" --armor --detach-sign -o "$dist/Release.gpg" "$dist/Release"
# Signed-By can hold the key itself (apt 2.3+), so users only download this one file.
# In deb822, continuation lines start with a space, and empty lines are written as " .".
{
  echo "Types: deb"
  echo "URIs: https://tgotwig.github.io/vidmerger"
  echo "Suites: stable"
  echo "Components: main"
  echo "Signed-By:"
  gpg --batch --armor --export "$fpr" | sed -e 's/^$/./' -e 's/^/ /'
} > vidmerger.sources

echo "APT repository in $site is signed with $fpr"
