#!/bin/sh
# Runs every tests/*.uc with ucode against the app's modules.
set -eu
cd "$(dirname "$0")"
LIB="$(cd ../root/usr/share/ucode && pwd)"
rc=0
for t in *.uc; do
	ucode -L "$LIB/*.uc" -L '/usr/lib/ucode/*.so' "$t" || { echo "FAIL: $t"; rc=1; }
done
exit $rc
