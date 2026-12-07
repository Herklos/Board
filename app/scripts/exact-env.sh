# Source from another app script.
app_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
exact_dir="$app_dir/.exact"
export EXACT="$exact_dir" EXACT_FEEDBACK=0
export CARGO_HOME="${CARGO_HOME:-$exact_dir/.hboard-tooling/cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$exact_dir/.hboard-tooling/rustup}"
export PATH="$CARGO_HOME/bin:$PATH"
export BUN_INSTALL_CACHE_DIR="$exact_dir/.hboard-tooling/bun-cache"
export CHROME="${CHROME:-/Applications/Google Chrome.app/Contents/MacOS/Google Chrome}"

bun_version=1.4.2
if [[ -n "${BUN:-}" ]]; then
    bun_bin="$BUN"
elif command -v bun >/dev/null && [[ "$(bun --version)" == "$bun_version" ]]; then
    bun_bin="$(command -v bun)"
else
    bun_bin="$HOME/.bun-$bun_version/bin/bun"
fi
if [[ ! -x "$bun_bin" || "$("$bun_bin" --version)" != "$bun_version" ]]; then
    printf 'Bun %s is required. Set BUN to its executable path.\n' "$bun_version" >&2
    exit 1
fi
