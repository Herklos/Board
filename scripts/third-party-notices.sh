#!/usr/bin/env bash
set -euo pipefail

if [[ $# -gt 1 || ( $# -eq 1 && "$1" != --check ) ]]; then
    echo "Usage: $0 [--check]" >&2
    exit 2
fi

cd "$(dirname "$0")/.."
metadata=$(mktemp)
trap 'rm -f "$metadata"' EXIT
cargo metadata --locked --format-version 1 > "$metadata"

python3 - "$metadata" "${1:-}" <<'PY'
import difflib
import json
from pathlib import Path
import sys

with Path(sys.argv[1]).open(encoding="utf-8") as metadata:
    workspace = json.load(metadata)

members = set(workspace["workspace_members"])
dependencies = sorted(
    (package for package in workspace["packages"] if package["id"] not in members),
    key=lambda package: (package["name"], package["version"], package["id"]),
)
lines = [
    "# Third-party notices",
    "",
    "Copyright (c) 2026 HERKLOS",
    "",
    "## Rust dependencies",
    "",
    "| Name | Version | License | Repository |",
    "| --- | --- | --- | --- |",
]
for package in dependencies:
    cells = [
        package["name"],
        package["version"],
        package["license"] or package["license_file"] or "—",
        package["repository"] or "—",
    ]
    lines.append("| " + " | ".join(cell.replace("|", r"\|") for cell in cells) + " |")

pin = Path("app/exact.pin").read_text(encoding="utf-8").strip()
lines.extend([
    "",
    "## Embedded UI",
    "",
    f"expo/exact ([repository](https://github.com/expo/exact)), commit `{pin}`.",
])
exact_license = Path(f"scripts/licenses/exact-{pin}.txt")
ibm_plex_license = Path("app/ui/assets/IBM-Plex-LICENSE.txt")
for label, path in (
    ("MIT License", exact_license),
    ("### IBM Plex (SIL Open Font License 1.1)", ibm_plex_license),
):
    lines.extend(["", label, ""])
    lines.extend(
        f"    {line}" if line else ""
        for line in path.read_text(encoding="utf-8").splitlines()
    )

notice = Path("THIRD_PARTY_NOTICES.md")
generated = "\n".join(lines) + "\n"
if sys.argv[2] == "--check":
    current = notice.read_text(encoding="utf-8") if notice.exists() else ""
    if current != generated:
        sys.stderr.writelines(difflib.unified_diff(
            current.splitlines(keepends=True),
            generated.splitlines(keepends=True),
            fromfile=str(notice),
            tofile="generated",
        ))
        sys.exit(1)
else:
    notice.write_text(generated, encoding="utf-8")
PY
