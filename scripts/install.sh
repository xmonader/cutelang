#!/usr/bin/env bash
# Copies Cute into DEST, or removes the files an earlier copy put there.
# Called by `make install` and `make uninstall`; DEST is $(DESTDIR)$(PREFIX).
#   install.sh install ROOT DEST   copies cutec, runtime, bindings and CMake files
#   install.sh uninstall DEST      removes exactly the files of the manifest
# The manifest, DEST/share/cute/install-manifest.txt, lists the files relative
# to DEST. Directories that become empty are removed; others stay.
set -euo pipefail

MANIFEST=share/cute/install-manifest.txt
TMPLIST="$(mktemp)"
trap 'rm -f -- "$TMPLIST"' EXIT

fail() {
  echo "install: $*" >&2
  exit 1
}

install_files() {
  local root="$1" dest="$2" src rel
  local -a rels=()
  local cutec="$root/target/release/cutec"
  [ -x "$cutec" ] || fail "$cutec is missing; run make build first"

  copy() {
    install -D -m "$3" -- "$1" "$dest/$2"
    rels+=("$2")
  }

  copy "$cutec" bin/cutec 755
  for src in "$root"/runtime/cute/*; do
    copy "$src" "include/cute/${src##*/}" 644
  done
  for src in "$root"/bindings/qt6/*.qapi; do
    copy "$src" "share/cute/bindings/qt6/${src##*/}" 644
  done
  for src in "$root"/cmake/CuteConfig.cmake "$root"/cmake/CuteTest.cmake \
      "$root"/cmake/CuteTestDiscover.cmake "$root"/cmake/modules/*.cmake; do
    copy "$src" "lib/cmake/Cute/${src#"$root"/cmake/}" 644
  done
  # What an earlier version installed and this one no longer has.
  if [ -f "$dest/$MANIFEST" ]; then
    while IFS= read -r rel; do
      [[ " ${rels[*]} " == *" $rel "* ]] || rm -f -- "$dest/$rel"
    done < "$dest/$MANIFEST"
  fi
  printf '%s\n' "${rels[@]}" > "$TMPLIST"
  install -D -m 644 -- "$TMPLIST" "$dest/$MANIFEST"
}

uninstall_files() {
  local dest="$1" rel dir
  local -a rels=()
  [ -f "$dest/$MANIFEST" ] || fail "no install manifest at $dest/$MANIFEST; nothing to uninstall"
  mapfile -t rels < "$dest/$MANIFEST"
  for rel in "${rels[@]}"; do
    rm -f -- "$dest/$rel"
  done
  rm -f -- "$dest/$MANIFEST"
  # Every directory above a file, deepest first. rmdir keeps a directory that
  # still holds something else.
  for rel in "${rels[@]}"; do
    dir="${rel%/*}"
    while [ "$dir" != "$rel" ]; do
      printf '%s\n' "$dir"
      [ "$dir" = "${dir%/*}" ] && break
      dir="${dir%/*}"
    done
  done | sort -u -r | while IFS= read -r dir; do
    rmdir -- "$dest/$dir" 2>/dev/null || true
  done
}

case "${1:-}" in
  install)
    [ $# -eq 3 ] || fail "usage: install.sh install ROOT DEST"
    install_files "$2" "$3"
    ;;
  uninstall)
    [ $# -eq 2 ] || fail "usage: install.sh uninstall DEST"
    uninstall_files "$2"
    ;;
  *)
    fail "usage: install.sh install ROOT DEST | uninstall DEST"
    ;;
esac
