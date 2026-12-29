#!/usr/bin/env bash
# Rootless fixture-only regression of the library audit. No real pacman,
# readelf, objdump, executable, package or host ABI is used.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mock=$tmp/bin
mkdir "$mock"
export MOCK_ROOT=$tmp

cat >"$mock/pacman" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
printf 'pacman %s\n' "$*" >>"$MOCK_ROOT/calls"
case "$1" in
  -Qi) [[ "$2" == glint-git ]]; key=qi ;;
  -Qqo)
    case "$2" in
      /usr/lib/libc.so.6) key=owner_c ;;
      /usr/lib/libgcc_s.so.1) key=owner_g ;;
      *) echo 'fixture: unexpected library path' >&2; exit 91 ;;
    esac ;;
  -Q)
    case "$2" in
      glibc) key=version_c ;;
      libgcc) key=version_g ;;
      *) echo 'fixture: unexpected owner' >&2; exit 92 ;;
    esac ;;
  *) exit 93 ;;
esac
cat "$MOCK_ROOT/$key"
exit "$(cat "$MOCK_ROOT/$key.status")"
MOCK
cat >"$mock/readelf" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ "$1" == -d && ( "$2" == fixture-glint || "$2" == fixture-daemon ) ]]
printf 'readelf %s\n' "$*" >>"$MOCK_ROOT/calls"
cat "$MOCK_ROOT/dynamic"
exit "$(cat "$MOCK_ROOT/dynamic.status")"
MOCK
cat >"$mock/objdump" <<'MOCK'
#!/usr/bin/env bash
set -euo pipefail
[[ "$1" == -T && ( "$2" == fixture-glint || "$2" == fixture-daemon ) ]]
printf 'objdump %s\n' "$*" >>"$MOCK_ROOT/calls"
cat "$MOCK_ROOT/symbols"
exit "$(cat "$MOCK_ROOT/symbols.status")"
MOCK
chmod +x "$mock/"*
export PATH="$mock:/usr/bin:/bin"
[[ $(command -v pacman) == "$mock/pacman" && $(command -v readelf) == "$mock/readelf" && $(command -v objdump) == "$mock/objdump" ]]

reset() {
  for key in qi owner_c owner_g version_c version_g dynamic symbols; do
    printf '0\n' >"$tmp/$key.status"
  done
  cat >"$tmp/qi" <<'OUT'
Name            : glint-git
Depends On      : glibc libgcc
Optional Deps   : None
OUT
  printf 'glibc\n' >"$tmp/owner_c"; printf 'libgcc\n' >"$tmp/owner_g"
  printf 'glibc 2.42-1\n' >"$tmp/version_c"; printf 'libgcc 16.1-1\n' >"$tmp/version_g"
  cat >"$tmp/dynamic" <<'OUT'
Dynamic section at offset 0x1000 contains 3 entries:
  Tag        Type                         Name/Value
 0x0000000000000001 (NEEDED)             Shared library: [libc.so.6]
 0x0000000000000001 (NEEDED)             Shared library: [libgcc_s.so.1]
 0x0000000000000000 (NULL)               0x0
OUT
  cat >"$tmp/symbols" <<'OUT'
fixture-glint:     file format elf64-x86-64

DYNAMIC SYMBOL TABLE:
0000000000000000      DF *UND*  0000000000000000 (GLIBC_2.9)  first
0000000000000000      DF *UND*  0000000000000000 (GLIBC_2.34) __libc_start_main
0000000000000000  w   DF *UND*  0000000000000000 (GLIBC_2.2.5) puts
OUT
  : >"$tmp/calls"
}
passes=0; failures=0
check() {
  local name=$1 expected=$2 wanted=$3; shift 3
  local status=0 output
  output=$(bash "$here/check-libraries.sh" glint-git "${@:-fixture-glint}" 2>&1) || status=$?
  if [[ ( $expected == pass && $status == 0 || $expected == fail && $status != 0 ) &&
        ( -z $wanted || $output == *"$wanted"* ) ]]; then
    printf 'PASS %s\n' "$name"; passes=$((passes+1))
  else
    printf 'FAIL %s: exit=%s expected=%s wanted=%s\n%s\n' "$name" "$status" "$expected" "$wanted" "$output"
    failures=$((failures+1))
  fi
}
reset; check clean pass 'needs GLIBC_2.34' fixture-glint fixture-daemon
if [[ $(grep -c '^readelf ' "$tmp/calls") == 2 && $(grep -c '^objdump ' "$tmp/calls") == 2 ]]; then
  echo 'PASS both named programs audited'; passes=$((passes+1))
else
  echo 'FAIL both named programs not audited'; failures=$((failures+1))
fi
reset; printf '7\n' >"$tmp/qi.status"; check qi_partial_nonzero fail ''
reset; printf '7\n' >"$tmp/dynamic.status"; check readelf_partial_nonzero fail ''
reset; : >"$tmp/dynamic"; printf '7\n' >"$tmp/dynamic.status"; check readelf_empty_nonzero fail ''
reset; printf '7\n' >"$tmp/symbols.status"; check objdump_partial_nonzero fail ''
reset; : >"$tmp/symbols"; printf '7\n' >"$tmp/symbols.status"; check objdump_empty_nonzero fail ''
reset; printf '7\n' >"$tmp/owner_c.status"; check owner_partial_nonzero fail ''
reset; printf '7\n' >"$tmp/version_c.status"; check version_partial_nonzero fail ''
reset; printf 'glibc 2.42-1 extra\n' >"$tmp/version_c"; check malformed_version fail ''
reset; printf 'glibc\nlibgcc\n' >"$tmp/owner_c"; check ambiguous_owner fail ''
reset; printf 'Name : glint-git\nDepends On      : glibc\n                  libgcc\nOptional Deps   : None\n' >"$tmp/qi"; check continued_deps pass 'declared'
reset; printf 'Name : glint-git\nDepends On      : glibc>=2.39 libgcc\n' >"$tmp/qi"; check versioned_declaration pass 'declared'
reset; printf 'Name : other-package\nDepends On : glibc libgcc\n' >"$tmp/qi"; check wrong_package_name fail ''
reset; printf 'Name : glint-git\nName : other-package\nDepends On : glibc libgcc\n' >"$tmp/qi"; check conflicting_duplicate_package_name fail ''
reset; printf 'Name : glint-git\nName : glint-git\nDepends On : glibc libgcc\n' >"$tmp/qi"; check identical_duplicate_package_name fail ''
reset; printf 'Depends On : glibc libgcc\n' >"$tmp/qi"; check missing_package_name fail ''
reset; printf 'Name : glint-git\nDepends On : glibc libgcc\nOptional Deps : None\n  Name : other-package\n' >"$tmp/qi"; check malformed_indented_duplicate_name fail ''
reset; printf 'Name : glint-git other-package\nDepends On : glibc libgcc\n' >"$tmp/qi"; check malformed_package_name fail ''
if [[ $(cat "$tmp/calls") == 'pacman -Qi glint-git' ]]; then
  echo 'PASS invalid package identity stops before library audit'; passes=$((passes+1))
else
  echo 'FAIL invalid package identity reached library audit'; failures=$((failures+1))
fi
reset; printf 'Name : glint-git\n' >"$tmp/qi"; check missing_dependency_field fail ''
reset; printf 'Name : glint-git\nDepends On : glibc\nDepends On : libgcc\n' >"$tmp/qi"; check duplicate_dependency_field fail ''
reset; printf 'Name : glint-git\nDepends On : glibc libgcc\nOptional Deps : None\n  Depends On : unexpected\n' >"$tmp/qi"; check malformed_indented_duplicate_dependency fail 'cannot bind unique Name and Depends On'
if [[ $(cat "$tmp/calls") == 'pacman -Qi glint-git' ]]; then
  echo 'PASS invalid dependency identity stops before library audit'; passes=$((passes+1))
else
  echo 'FAIL invalid dependency identity reached library audit'; failures=$((failures+1))
fi
reset; printf 'Name : glint-git\nDepends On : glibc\n' >"$tmp/qi"; check missing_owner_declaration fail 'does not depend'
reset; cat >>"$tmp/symbols" <<'OUT'
0000000000000000 g    DF .text  0000000000000000 GLIBC_99.99 exported
0000000000000000      DF *UND*  0000000000000000 Base GLIBC_88.88
0000000000000000      DF *UND*  0000000000000000 (GLIBC_2.3) GLIBC_77.77
0000000000000000      DF *UND*  0000000000000000 GLIBC_66.66
OUT
check symbol_names_and_defined_versions pass 'needs GLIBC_2.34'
reset; printf 'DYNAMIC SYMBOL TABLE:\n0000000000000000      DF *UND* 0000000000000000 Base GLIBC_88.88\n' >"$tmp/symbols"; check no_numeric_version pass 'no numeric GLIBC requirement observed'
reset; printf 'DYNAMIC SYMBOL TABLE:\n0000000000000000      DF *UND* 0000000000000000 (GLIBC_PRIVATE) private\n' >"$tmp/symbols"; check nonnumeric_version_not_claimed pass 'no numeric GLIBC requirement observed'
reset; printf '0000000000000000      DF *UND* 0000000000000000 (GLIBC_2..99) malformed\n' >>"$tmp/symbols"; check malformed_numeric_version fail ''
reset; printf '0000000000000000      DF *UND* badsize (GLIBC_99.99) malformed\n' >>"$tmp/symbols"; check malformed_undefined_size fail ''
reset; printf 'nothex      DF *UND* 0000000000000000 (GLIBC_99.99) malformed\n' >>"$tmp/symbols"; check malformed_undefined_address fail ''
reset; printf 'DYNAMIC SYMBOL TABLE:\n' >>"$tmp/symbols"; check duplicate_symbol_table fail ''
reset; printf 'libgcc 2.42-1\n' >"$tmp/version_c"; check wrong_version_owner fail ''
reset; printf '0000000000000000      DF *UND* 0000000000000000 GLIBC_99.99 malformed\n' >>"$tmp/symbols"; check unparenthesized_numeric_version fail ''
reset; printf '0000000000000000 *UND* 0000000000000000 (GLIBC_99.99) malformed\n' >>"$tmp/symbols"; check compact_undefined_flags fail ''
reset; printf '0000000000000000 D F *UND* 0000000000000000 (GLIBC_99.99) malformed\n' >>"$tmp/symbols"; check shortened_flag_columns fail ''
reset; printf '0000000000000000 X    DF *UND* 0000000000000000 (GLIBC_99.99) malformed\n' >>"$tmp/symbols"; check invalid_flag_character fail ''
reset; printf '%s %7s *UND* %s (GLIBC_2.50) all_blank_flags\n' 0000000000000000 '' 0000000000000000 >>"$tmp/symbols"; check legal_all_blank_flags pass 'needs GLIBC_2.50'
reset; printf '0000000000000000 g    DF .text 0000000000000000 GLIBC_99.99 *UND*\n' >>"$tmp/symbols"; check literal_undefined_symbol_name pass 'needs GLIBC_2.34'
reset; printf 'garbled objdump output\n' >"$tmp/symbols"; check no_symbol_table fail ''
reset; printf 'There is no dynamic section in this file.\n' >"$tmp/dynamic"; check no_needed fail ''
reset; printf ' 0x0000000000000001 NEEDED Shared library: [unobserved.so]\n' >>"$tmp/dynamic"; check malformed_known_needed_beside_valid fail ''
reset; printf ' 0x0000000000000001 (OTHER) Shared library: [unobserved.so]\n' >>"$tmp/dynamic"; check wrong_label_for_needed_tag fail ''
reset; printf ' 0x0000000000000002 (NEEDED) Shared library: [libc.so.6]\n' >>"$tmp/dynamic"; check wrong_numeric_needed_tag fail ''
reset; printf ' 0x0000000000000001 (NEEDED) Shared library: libc.so.6\n' >"$tmp/dynamic"; check malformed_needed fail ''
reset; printf ' 0x0000000000000001 (NEEDED) Shared library: [../libc.so.6]\n' >"$tmp/dynamic"; check path_traversal fail ''
if grep -F 'pacman -Qqo /usr/lib/../libc.so.6' "$tmp/calls" >/dev/null; then
  echo 'FAIL malformed library reached owner lookup'; failures=$((failures+1))
else
  echo 'PASS malformed library rejected before owner lookup'; passes=$((passes+1))
fi
printf 'RESULT %s passed, %s failed\n' "$passes" "$failures"
(( failures == 0 ))
