#!/usr/bin/env bash
# tuiOS one-step setup for Android (Termux).
#
# Installs the build tools, clones (or updates) tuiOS, builds it, and adds a `tuios`
# command. Safe to re-run: it updates and rebuilds instead of duplicating anything.
#
# Usage (inside Termux):
#   bash x/android-setup.sh [--dir PATH] [--branch NAME] [--jobs N] [--with-api] [--skip-upgrade]
# Or without cloning first:
#   curl -fsSL https://raw.githubusercontent.com/benmulligan4/tuiOS/tuiOS/x/android-setup.sh | bash

set -euo pipefail

REPO_URL="${TUIOS_REPO_URL:-https://github.com/benmulligan4/tuiOS.git}"

say()  { printf '\n\033[1;36m==> %s\033[0m\n' "$1"; }
warn() { printf '\033[1;33m[!] %s\033[0m\n' "$1"; }
die()  { printf '\033[1;31m[x] %s\033[0m\n' "$1" >&2; exit 1; }

usage() {
    [ -f "$0" ] && sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'
    cat <<'EOF'

Options:
  --dir PATH       Where to put tuiOS (default: ~/tuios). Must not be shared storage.
  --branch NAME    Git branch to check out (default: the repository default)
  --jobs N         Limit parallel compile jobs (helps on low-RAM devices)
  --with-api       Also install the termux-api package (needs the Termux:API app)
  --skip-upgrade   Don't run `pkg upgrade` first

Set TUIOS_REPO_URL to clone from a fork instead of the main repository.
EOF
}

append_once() {
    local line="$1" file="$2"
    touch "$file"
    grep -qxF "$line" "$file" || printf '%s\n' "$line" >> "$file"
}

# Wrapped in a function so `curl ... | bash` reads the whole script before running it
main() {
    local dir="$HOME/tuios" branch="" jobs="" with_api=0 upgrade=1
    while [ $# -gt 0 ]; do
        case "$1" in
            --dir) dir="${2:?--dir needs a path}"; shift 2 ;;
            --branch) branch="${2:?--branch needs a name}"; shift 2 ;;
            --jobs) jobs="${2:?--jobs needs a number}"; shift 2 ;;
            --with-api) with_api=1; shift ;;
            --skip-upgrade) upgrade=0; shift ;;
            -h|--help) usage; exit 0 ;;
            *) die "Unknown option: $1 (see --help)" ;;
        esac
    done

    # ── Preflight ──────────────────────────────────────────────────────────
    if [ -z "${TERMUX_VERSION:-}" ] && [[ "${PREFIX:-}" != *com.termux* ]]; then
        die "This script is for Termux on Android. On a desktop, use x/setup.sh instead."
    fi
    case "$(uname -m)" in
        aarch64|arm64) ;;
        *) warn "Untested CPU architecture '$(uname -m)' — continuing anyway." ;;
    esac
    case "$dir" in
        /sdcard*|/storage*|"$HOME"/storage*)
            die "Shared storage is mounted noexec, so tuiOS can't run from '$dir'. Use a folder under $HOME." ;;
    esac

    # ── Packages ───────────────────────────────────────────────────────────
    say "Installing build tools"
    pkg update -y
    if [ "$upgrade" -eq 1 ]; then
        # Keep the maintainer's version of changed config files instead of prompting
        pkg upgrade -y -o Dpkg::Options::=--force-confnew
    fi
    local pkgs=(rust git python clang make pkg-config openssl binutils)
    [ "$with_api" -eq 1 ] && pkgs+=(termux-api)
    pkg install -y "${pkgs[@]}"

    # ── Source ─────────────────────────────────────────────────────────────
    if [ -d "$dir/.git" ]; then
        say "Updating tuiOS in $dir"
        # Installs made before the repository was renamed still point at the old address
        case "$(git -C "$dir" remote get-url origin 2>/dev/null || true)" in
            *github.com[:/]benmulligan4/TUIX|*github.com[:/]benmulligan4/TUIX.git)
                git -C "$dir" remote set-url origin "$REPO_URL" ;;
        esac
        git -C "$dir" fetch origin
        if [ -n "$branch" ] && [ "$(git -C "$dir" branch --show-current)" != "$branch" ]; then
            git -C "$dir" checkout "$branch"
        fi
        git -C "$dir" pull --ff-only || warn "Couldn't fast-forward (local changes?) — building what's there."
    elif [ -e "$dir" ] && [ -n "$(ls -A "$dir" 2>/dev/null)" ]; then
        die "'$dir' exists and isn't a git clone. Move it or pass --dir."
    else
        say "Cloning tuiOS into $dir"
        if [ -n "$branch" ]; then
            git clone --branch "$branch" "$REPO_URL" "$dir"
        else
            git clone "$REPO_URL" "$dir"
        fi
    fi

    # ── Build ──────────────────────────────────────────────────────────────
    say "Building tuiOS (the first build can take 5–20 minutes)"
    local log="$dir/termux-build.log"
    local build=(cargo build --release --manifest-path "$dir/Cargo.toml")
    [ -n "$jobs" ] && build+=(-j "$jobs")
    if ! "${build[@]}" 2>&1 | tee "$log"; then
        # Out-of-memory kills show up as SIGKILL; retry with fewer parallel jobs
        if [ -z "$jobs" ] && grep -qE "SIGKILL|signal: 9|Killed" "$log"; then
            warn "The build ran out of memory — retrying with 2 parallel jobs."
            cargo build --release --manifest-path "$dir/Cargo.toml" -j 2 2>&1 | tee "$log" \
                || die "Build failed. See $log"
        else
            die "Build failed. See $log"
        fi
    fi
    rm -f "$log"

    # ── Shell integration ──────────────────────────────────────────────────
    say "Adding the 'tuios' command"
    local launcher="$PREFIX/bin/tuios"
    cat > "$launcher" <<EOF
#!$PREFIX/bin/sh
# Generated by tuiOS x/android-setup.sh
# tuiOS finds config/ and downloads/ relative to the working directory
cd "$dir" || exit 1
# App Store "global" installs live in ~/.cargo/bin
export PATH="\$HOME/.cargo/bin:\$PATH"
exec ./target/release/tuios_rust "\$@"
EOF
    chmod 755 "$launcher"
    append_once 'export PATH="$HOME/.cargo/bin:$PATH"' "$HOME/.bashrc"

    # ── Keyboard ───────────────────────────────────────────────────────────
    local props="$HOME/.termux/termux.properties"
    mkdir -p "$HOME/.termux"
    if grep -qE '^[[:space:]]*extra-keys[[:space:]]*=' "$props" 2>/dev/null; then
        warn "Keeping your existing extra-keys row in $props."
    else
        say "Adding an extra-keys row (Esc, Tab, Ctrl, Alt, F12, arrows, keyboard)"
        cat >> "$props" <<'EOF'

# Added by tuiOS x/android-setup.sh
extra-keys = [['ESC','TAB','CTRL','ALT','F12','UP','ENTER'], \
              ['SHIFT','HOME','END','KEYBOARD','LEFT','DOWN','RIGHT']]
EOF
        command -v termux-reload-settings >/dev/null && termux-reload-settings || true
    fi

    say "tuiOS is ready"
    echo "Start it any time by typing:  tuios"
    [ "$with_api" -eq 0 ] && echo "Optional: install the Termux:API app, then re-run with --with-api for Wi-Fi details."
    echo "Tip: on Android 12+, see docs/mobile-setup.md if apps get killed in the background."
}

main "$@"
