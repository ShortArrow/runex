#!/bin/bash
# Usage: run.sh <directory holding main/binary-*/Packages*>; prints one line per case.
export DEBIAN_FRONTEND=noninteractive LC_ALL=C
. /etc/os-release; echo "### $PRETTY_NAME"
rm -f /etc/apt/sources.list /etc/apt/sources.list.d/*
dpkg-query -W -f '${Package} ${Version}\n' apt gpgv sqv 2>/dev/null
ls /usr/lib/apt/methods | grep -E 'gpgv|sqv' | tr '\n' ' '; echo
try() {
  rm -rf /srv/r; [ -n "$KEEP" ] || rm -rf /var/lib/apt/lists/*; mkdir -p /srv/r/dists/stable; cp -r "$1/main" /srv/r/dists/stable/
  cp "/probe/$3" /srv/r/dists/stable/InRelease; cp "/probe/$2" /srv/key.gpg; chmod -R a+rX /srv
  echo "deb [signed-by=/srv/key.gpg] file:/srv/r stable main" > /etc/apt/sources.list
  out=$(apt-get update 2>&1); rc=$?
  n=$(apt-cache policy runex | grep -c Candidate)
  echo "CASE $4 | rc $rc | runex offered: $n"
  echo "$out" | grep -E '^(W|E):' | sed 's/^/    /' | cut -c1-330
}
try "$1" live.gpg InRelease "1 today"
try "$1" rsa-last.gpg InRelease "2 RSA-4096 key added to the keyring"
try "$1" live.gpg In-rsa "3 RSA-4096 signature added, key unknown to the client"
try "$1" v6-first.gpg InRelease "4 v6 ML-DSA key added first"
try "$1" v6-last.gpg InRelease "5 v6 ML-DSA key added last"
try "$1" v6-gap.gpg InRelease "6 v6 ML-DSA key last, not next to the signing key"
try "$1" live.gpg In-v6-last "7 v6 signature added after today's"
try "$1" live.gpg In-v6-first "8 v6 signature added before today's"
try "$1" deb.gpg InRelease "9 client holds only keys that did not sign"
try "$1" v6-between.gpg InRelease "10 v6 ML-DSA key between the standby and the signing key"
try "$1" v6-gap.gpg In-v6-last "11 v6 key last after the standby key, and v6 signature last"
try "$1" live.gpg InRelease "12a today, leaving an index behind"
sleep 1; KEEP=1 try "$1" deb.gpg InRelease "12b the same machine, holding only keys that did not sign"
