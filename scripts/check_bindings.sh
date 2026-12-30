#!/usr/bin/env bash
# The committed bindings must be exactly what cute-bindgen writes for the
# installed Qt, and must contain every public class of moc's metadata.
# Skips the comparison when another Qt version is installed.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

have="$(qmake6 -query QT_VERSION)"
want="$(sed -n '1s/.*from Qt \([0-9.]*\)\. .*/\1/p' "$ROOT/bindings/qt6/QtCore.qapi")"
if [ "$have" != "$want" ]; then
  echo "skip bindings: generated from Qt $want, installed is Qt $have"
  exit 0
fi

# Two independent runs: equal output also shows that a run is reproducible.
for run in 1 2; do
  "$ROOT/target/release/cute-bindgen" --out-dir "$TMP/$run" --overrides "$ROOT/bindings/qt6/overrides" \
    --report "$TMP/$run.report" &
done
wait -n
wait -n
for file in "$TMP"/1/*.qapi; do
  name="$(basename "$file")"
  cmp "$file" "$TMP/2/$name"
  cmp "$file" "$ROOT/bindings/qt6/$name"
done
cmp "$TMP/1.report" "$TMP/2.report"
for file in "$ROOT"/bindings/qt6/Qt[!C]*.qapi "$ROOT/bindings/qt6/QtCore.qapi"; do
  name="$(basename "$file" .qapi)"
  [ -f "$TMP/1/$name.qapi" ] || echo "skip bindings of $name: it is not installed"
done
echo "ok   bindings are reproducible and up to date"

# The report names classes, enums and rules too, not only functions.
for want in $'QtCore\tclass template\tclass QList' \
    $'QtWidgets\tnot public: only a subclass may name it\tenum QAbstractItemView::State' \
    $'QtCore\toverride rule @skip\tQObject::disconnect'; do
  grep -qxF -- "$want" "$TMP/1.report" || { echo "FAIL report: no line '$want'"; exit 1; }
done
echo "ok   the report lists classes, enums and rules"

python3 - "$ROOT/bindings/qt6" "$(qmake6 -query QT_INSTALL_ARCHDATA)/metatypes" "$(qmake6 -query QT_INSTALL_HEADERS)" <<'PY'
import json, pathlib, re, sys

bindings, metatypes, headers = map(pathlib.Path, sys.argv[1:])
failed = False
for module in ["Core", "Gui", "Widgets", "Network", "Qml", "Quick", "Sql", "Svg", "SvgWidgets", "PrintSupport", "Xml", "QuickControls2", "QuickWidgets", "UiTools", "DBus", "OpenGL", "OpenGLWidgets", "Help"]:
    if not list(metatypes.glob(f"qt6{module.lower()}_*metatypes.json")) or not (headers / f"Qt{module}").is_dir():
        print(f"skip Qt{module}: it is not installed")
        continue
    text = (bindings / f"Qt{module}.qapi").read_text()
    declared = set(re.findall(r"^extern (?:struct|object) ([\w.]+)", text, re.M))
    path = sorted(metatypes.glob(f"qt6{module.lower()}_*metatypes.json"))[0]
    public = set()
    for unit in json.loads(path.read_text()):
        header = headers / f"Qt{module}" / pathlib.Path(unit["inputFile"]).name
        if header.name.endswith("_p.h") or not header.exists():
            continue
        for c in unit["classes"]:
            name = c["qualifiedClassName"].replace("::", ".")
            # QVulkanWindow is only declared when the Vulkan headers are there.
            if (c.get("object") or c.get("gadget")) and "Private" not in name and name != "QVulkanWindow":
                public.add(name)
    missing = sorted(public - declared)
    print(f"{'FAIL' if missing else 'ok  '} Qt{module}: {len(public)} classes in moc's metadata, {len(missing)} missing {' '.join(missing)}")
    failed |= bool(missing)
sys.exit(failed)
PY
