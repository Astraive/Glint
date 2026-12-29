#!/usr/bin/env bash
# The shared libraries that installed Glint programs load, against what the
# Arch package declares (REL-004). A program that starts to link GTK or
# WebKitGTK fails here until the package depends on the one it was built with.
#
#   check-libraries.sh PACKAGE PROGRAM...
set -euo pipefail
export LC_ALL=C

fail() { echo "check-libraries: $*" >&2; exit 1; }
(( $# >= 2 )) || fail 'expected PACKAGE and at least one PROGRAM'
package=$1
shift
[[ $package =~ ^[[:alnum:]@._+-]+$ && $package != -* ]] || fail "invalid package argument"

# Observe command success before consuming its output. Process substitution
# would hide a failed pacman/readelf, and echo hides command-substitution status.
if ! info=$(pacman -Qi "$package"); then
  fail "cannot read the installed package $package"
fi
if ! dependencies=$(printf '%s\n' "$info" | awk -v expected="$package" '
  /^[[:blank:]]*Name[[:blank:]]*:/ {
    names++
    if ($0 !~ /^Name[[:blank:]]*:/) { bad = 1; active = 0; next }
    name = $0
    sub(/^Name[[:space:]]*:[[:space:]]*/, "", name)
    sub(/[[:space:]]+$/, "", name)
    if (name != expected) bad = 1
    active = 0; next
  }
  /^[[:blank:]]*Depends On[[:blank:]]*:/ {
    seen++
    if ($0 !~ /^Depends On[[:blank:]]*:/) { bad = 1; active = 0; next }
    sub(/^Depends On[[:space:]]*:[[:space:]]*/, "")
    text = $0; active = 1; next
  }
  active && /^[[:blank:]]+/ { text = text " " $0; next }
  { active = 0 }
  END {
    if (names != 1 || seen != 1 || bad) exit 1
    gsub(/^[[:space:]]+|[[:space:]]+$/, "", text)
    if (text == "None") exit 0
    if (text == "") exit 1
    n = split(text, fields, /[[:space:]]+/)
    for (i = 1; i <= n; i++) {
      if (fields[i] !~ /^[[:alnum:]@._+-]+(([<>]=?|=)[^<>=[:space:]]+)?$/ ||
          fields[i] == "None") exit 1
      sub(/[<>=].*$/, "", fields[i])
      if (fields[i] !~ /^[[:alnum:]@._+-]+$/) exit 1
      print fields[i]
    }
  }'); then
  fail "cannot bind unique Name and Depends On to $package"
fi
mapfile -t declared <<< "$dependencies"
failed=0
for program in "$@"; do
  [[ -n $program && $program != -* ]] || fail "invalid program argument"
  if ! dynamic=$(readelf -d "$program"); then
    fail "$program: readelf failed"
  fi
  if ! needed=$(printf '%s\n' "$dynamic" | awk '
    /^[[:space:]]*0x0*1[[:space:]]/ || /\(NEEDED\)/ ||
    /^[[:space:]]*0x[[:xdigit:]]+[[:space:]]+NEEDED([[:space:]]|$)/ {
      if ($0 !~ /^[[:space:]]*0x0*1[[:space:]]+\(NEEDED\)[[:space:]]+Shared library:[[:space:]]+\[[^][]+\][[:space:]]*$/) {
        bad = 1; next
      }
      sub(/^.*Shared library:[[:space:]]+\[/, "")
      sub(/\][[:space:]]*$/, "")
      if ($0 !~ /^[[:alnum:]_.+-]+$/ || $0 == "." || $0 == "..") {
        bad = 1; next
      }
      print; count++
    }
    END { if (bad || !count) exit 1 }'); then
    fail "$program: no valid NEEDED library list"
  fi
  while IFS= read -r library; do
    if ! owner=$(pacman -Qqo "/usr/lib/$library"); then
      fail "$program: cannot identify owner of $library"
    fi
    [[ $owner =~ ^[[:alnum:]@._+-]+$ && $owner != -* ]] || fail "$program: invalid owner of $library"
    if [[ " ${declared[*]} " == *" $owner "* ]]; then
      if ! version_info=$(pacman -Q "$owner"); then
        fail "$program: cannot read installed version of $owner"
      fi
      [[ $version_info =~ ^([[:alnum:]@._+-]+)[[:blank:]]+([^[:space:]]+)$ &&
         ${BASH_REMATCH[1]} == "$owner" ]] || fail "$program: invalid installed version of $owner"
      echo "$program: $library, $owner ${BASH_REMATCH[2]}, declared"
    else
      echo "$program: $library belongs to $owner, which $package does not depend on"
      failed=1
    fi
  done <<< "$needed"

  if ! symbols=$(objdump -T "$program"); then
    fail "$program: objdump failed"
  fi
  # GNU objdump ELF output has seven positional flag characters (spaces
  # are valid), then the section, size, version and name. See --syms and
  # --dynamic-syms in https://sourceware.org/binutils/docs/binutils/objdump.html
  # Only an undefined row's numeric version field is evidence, not a name.
  if ! versions=$(printf '%s\n' "$symbols" | awk '
    /^[[:space:]]*DYNAMIC SYMBOL TABLE:[[:space:]]*$/ { tables++; next }
    tables == 1 && /(^|[[:blank:]])\*UND\*([[:blank:]]|$)/ {
      # Match the address and exactly one separator, then read the full
      # seven-character flags field without collapsing any blank positions.
      if (!match($0, /^[[:blank:]]*[[:xdigit:]]+[[:blank:]]/)) { bad = 1; next }
      offset = RLENGTH
      flags = substr($0, offset+1, 7)
      rest = substr($0, offset+8)
      if (flags !~ /^[lgu! ][w ][C ][W ][Ii ][dD ][FfO ]$/ || rest !~ /^[[:blank:]]+/) {
        bad = 1; next
      }
      sub(/^[[:blank:]]+/, "", rest)
      n = split(rest, fields, /[[:blank:]]+/)
      # A defined row may have a literal *UND* in its symbol name.
      if (fields[1] != "*UND*") next
      if (n < 3 || fields[2] !~ /^[[:xdigit:]]+$/) { bad = 1; next }
      # A sole field after the size is the name, not a version record.
      if (n == 3) next
      version = fields[3]
      if (version ~ /^\(?GLIBC_[0-9]/) {
        if (version !~ /^\(GLIBC_[0-9]+(\.[0-9]+)+\)$/) { bad = 1; next }
        print substr(version, 2, length(version)-2)
      }
    }
    END { if (tables != 1 || bad) exit 1 }'); then
    fail "$program: invalid dynamic-symbol observation"
  fi
  if [[ -n "$versions" ]]; then
    if ! highest=$(printf '%s\n' "$versions" | sort -Vu | tail -1); then
      fail "$program: cannot compare numeric GLIBC versions"
    fi
    echo "$program: needs $highest"
  else
    echo "$program: no numeric GLIBC requirement observed"
  fi
done
exit "$failed"
