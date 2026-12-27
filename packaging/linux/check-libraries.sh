#!/usr/bin/env bash
# The shared libraries that installed Glint programs load, against what the
# Arch package declares (REL-004). A program that starts to link GTK or
# WebKitGTK fails here until the package depends on the one it was built with.
#
#   check-libraries.sh PACKAGE PROGRAM...
set -euo pipefail

package=$1
shift
mapfile -t declared < <(pacman -Qi "$package" | sed -n 's/^Depends On *: *//p' | tr -s ' ' '\n')
failed=0
for program in "$@"; do
  while read -r library; do
    owner=$(pacman -Qqo "/usr/lib/$library")
    if [[ " ${declared[*]} " == *" $owner "* ]]; then
      echo "$program: $library, $owner $(pacman -Q "$owner" | cut -d' ' -f2), declared"
    else
      echo "$program: $library belongs to $owner, which $package does not depend on"
      failed=1
    fi
  done < <(readelf -d "$program" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p')
  echo "$program: needs $(objdump -T "$program" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)"
done
exit "$failed"
