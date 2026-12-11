#!/usr/bin/env bash
set -euo pipefail
root="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
# Prefer a normal system compiler. This host also has a user-local Zig/Clang
# fallback because installing Debian's build-essential requires interactive sudo.
if ! command -v cc >/dev/null && [[ -x "$HOME/.local/bin/slam-rat-cc" ]]; then
  export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$HOME/.local/bin/slam-rat-cc"
fi
cd "$root"
exec cargo "$@"
