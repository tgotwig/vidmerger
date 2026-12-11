#!/bin/sh
# Usage: apk-repo.sh <SITE_DIR> <KEY_FILE>
# Builds a signed APK repository in <SITE_DIR>/alpine/<arch> from the .apk files there.
# <KEY_FILE> is the RSA private key (PEM) that signs each APKINDEX. apk index and abuild-sign
# only exist on Alpine, so they run with docker in an alpine container.
# Result:
#   alpine/<arch>/APKINDEX.tar.gz with all versions of each architecture
#   vidmerger.rsa.pub (public key for /etc/apk/keys/)
set -eu

site=$(cd "${1:?usage: apk-repo.sh <SITE_DIR> <KEY_FILE>}" && pwd)
key_file=${2:?usage: apk-repo.sh <SITE_DIR> <KEY_FILE>}
key=$(cd "$(dirname "$key_file")" && pwd)/$(basename "$key_file")

# The key is mounted as vidmerger.rsa, because abuild-sign names the signature after it
# (.SIGN.RSA.vidmerger.rsa.pub), and apk looks for a key with that name in /etc/apk/keys/
docker run --rm -v "$site:/site" -v "$key:/keys/vidmerger.rsa:ro" alpine:latest sh -euc '
  apk add --quiet abuild openssl
  for dir in /site/alpine/*/; do
    cd "$dir"
    rm -f APKINDEX.tar.gz
    # The packages are signed with throwaway keys of the build jobs, the signed index is what apk trusts
    apk index --quiet --allow-untrusted --description vidmerger -o APKINDEX.tar.gz vidmerger-*.apk
    abuild-sign -q -k /keys/vidmerger.rsa APKINDEX.tar.gz
    echo "APK repository in $dir has: $(ls vidmerger-*.apk | tr "\n" " ")"
  done
  openssl rsa -in /keys/vidmerger.rsa -pubout -out /site/vidmerger.rsa.pub 2> /dev/null
  chown -R '"$(id -u):$(id -g)"' /site/alpine /site/vidmerger.rsa.pub
'
