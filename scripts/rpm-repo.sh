#!/bin/sh
# Builds a signed DNF repository in <SITE_DIR>/rpm from the .rpm files in <SITE_DIR>/rpm/packages.
# zypper (openSUSE) reads the same repository and the same vidmerger.repo file.
# Needs createrepo_c (package createrepo-c) and gpg with exactly one secret key, which signs the repository.
# Result:
#   rpm/repodata/ (with repomd.xml.asc, the signature dnf checks with repo_gpgcheck)
#   rpm/vidmerger.asc (public key)
#   vidmerger.repo (file for /etc/yum.repos.d/)
set -eu

site=${1:?usage: rpm-repo.sh <SITE_DIR>}
cd "$site"

fpr=$(gpg --batch --list-secret-keys --with-colons | awk -F: '/^fpr/ {print $10; exit}')
if [ -z "$fpr" ]; then
  echo "No secret GPG key found to sign the repository" >&2
  exit 1
fi

rm -rf rpm/repodata
createrepo_c --quiet rpm
# The metadata holds the checksum of every package, so signing it covers the packages too
gpg --batch --yes --local-user "$fpr" --armor --detach-sign -o rpm/repodata/repomd.xml.asc rpm/repodata/repomd.xml
gpg --batch --armor --export "$fpr" > rpm/vidmerger.asc

cat > vidmerger.repo <<REPO
[vidmerger]
name=vidmerger
baseurl=https://tgotwig.github.io/vidmerger/rpm
enabled=1
gpgcheck=0
repo_gpgcheck=1
gpgkey=https://tgotwig.github.io/vidmerger/rpm/vidmerger.asc
REPO

echo "DNF repository in $site/rpm is signed with $fpr"
