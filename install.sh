#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Install a packaged blackdroid artifact. The target host needs no Rust toolchain.
#
#   ./install.sh                 install under /usr (asks for root through pkexec)
#   ./install.sh --no-desktop    install the daemon and CLI only
#   ./install.sh --check         verify the artifact without writing anything
#   ./install.sh --prefix DIR    stage under DIR (used by packaging tests)
#   ./install.sh --from-release  download the newest v* package release and install it
#   curl -fsSL .../install.sh | sh -s -- --from-release
#
# `bdroid setup` remains the only host-setup entry point; this script only installs the
# package files. `bdroid setup` then downloads the GPU-matched runtime; images stay explicit.

set -eu

prefix=/usr
check_only=0
with_desktop=1
from_release=0
release_tag=""

usage() {
    cat <<'EOF'
usage: ./install.sh [--check] [--prefix DIR] [--no-desktop] [--from-release [TAG]]
       curl -fsSL https://raw.githubusercontent.com/hateoff0/blackdroid/main/install.sh | sh -s -- --from-release [TAG]

  --check        verify SHA256SUMS and the packaged binary version, write nothing
  --prefix DIR   install under DIR instead of /usr (staging and packaging tests)
  --no-desktop   install the daemon and CLI only; skip the launcher, its desktop
                 entries and icons (bdroid-shell and bdroid-pointer stay)
  --from-release [TAG]
                 download a GitHub release (default: the newest v* package release),
                 verify its SHA256, then install from the extracted artifact

After installing under /usr the script asks whether to run `bdroid setup` with the
missing host-tool packages; `bdroid setup` also downloads the GPU-matched runtime.
EOF
}

die() {
    echo "install.sh: $*" >&2
    exit 1
}

while [ $# -gt 0 ]; do
    case "$1" in
        --check)
            check_only=1
            shift
            ;;
        --prefix)
            [ $# -ge 2 ] || die "--prefix needs a directory"
            prefix=$2
            shift 2
            ;;
        --prefix=*)
            prefix=${1#*=}
            shift
            ;;
        --no-desktop)
            with_desktop=0
            shift
            ;;
        --from-release)
            from_release=1
            if [ $# -ge 2 ] && [ "${2#-}" = "$2" ]; then
                release_tag=$2
                shift
            fi
            shift
            ;;
        --from-release=*)
            from_release=1
            release_tag=${1#*=}
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            usage >&2
            die "unknown argument: $1"
            ;;
    esac
done

# Download a packaged release into the user cache and point `here` at the extracted tree.
fetch_release() {
    tag=$1
    command -v curl >/dev/null 2>&1 || die "curl is required for --from-release"
    command -v tar >/dev/null 2>&1 || die "tar is required for --from-release"
    command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required (coreutils)"
    [ "$(uname -m)" = "x86_64" ] || die "no release artifact for $(uname -m); only x86_64-unknown-linux-gnu is published"
    target=x86_64-unknown-linux-gnu
    if [ -z "$tag" ]; then
        api=$(curl -fsSL --connect-timeout 10 --max-time 60 \
            'https://api.github.com/repos/hateoff0/blackdroid/releases?per_page=100') \
            || die "cannot read the release list; pass --from-release v0.1.0"
        tag=$(printf '%s\n' "$api" | grep -o '"tag_name": *"[^"]*"' \
            | sed -n 's/.*"\(v[0-9][^"]*\)"/\1/p' | head -n 1)
        [ -n "$tag" ] || die "no packaged release found; pass --from-release v0.1.0 or build with cargo xtask package"
    fi
    case $tag in
        v*) ;;
        *) tag=v$tag ;;
    esac
    version=${tag#v}
    case $version in
        ""|*[!0-9A-Za-z._-]*) die "invalid release tag: $tag" ;;
    esac
    if [ -n "${XDG_CACHE_HOME:-}" ]; then
        cache=$XDG_CACHE_HOME/bdroid/install
    elif [ -n "${HOME:-}" ]; then
        cache=$HOME/.cache/bdroid/install
    else
        cache=${TMPDIR:-/tmp}/bdroid-install
    fi
    mkdir -p "$cache"
    archive=$cache/bdroid-$version-$target.tar.gz
    sums=$cache/SHA256SUMS-$tag
    base=https://github.com/hateoff0/blackdroid/releases/download/$tag
    expected=""
    if [ -f "$archive" ] && [ -f "$sums" ]; then
        expected=$(awk -v name="bdroid-$version-$target.tar.gz" \
            '{ n=$NF; sub(/^\.\//, "", n); if (n == name) { print $1; exit } }' "$sums")
    fi
    if [ -z "$expected" ] || [ "$(sha256sum "$archive" | awk '{ print $1 }')" != "$expected" ]; then
        rm -f "$archive" "$sums"
        echo "install.sh: downloading $tag ($target)" >&2
        curl -fsSL --connect-timeout 10 --max-time 600 \
            -o "$archive" "$base/bdroid-$version-$target.tar.gz" \
            || die "cannot download $base/bdroid-$version-$target.tar.gz"
        curl -fsSL --connect-timeout 10 --max-time 60 \
            -o "$sums" "$base/SHA256SUMS" \
            || die "cannot download $base/SHA256SUMS"
        expected=$(awk -v name="bdroid-$version-$target.tar.gz" \
            '{ n=$NF; sub(/^\.\//, "", n); if (n == name) { print $1; exit } }' "$sums")
        [ -n "$expected" ] || die "SHA256SUMS for $tag does not list bdroid-$version-$target.tar.gz"
        actual=$(sha256sum "$archive" | awk '{ print $1 }')
        [ "$actual" = "$expected" ] || die "checksum mismatch for $archive"
    fi
    rm -rf "$cache/bdroid-$version-$target"
    tar -xzf "$archive" -C "$cache" || die "cannot extract $archive"
    here=$cache/bdroid-$version-$target
    [ -x "$here/install.sh" ] || die "archive does not contain install.sh"
}

if [ "$from_release" -eq 1 ]; then
    fetch_release "$release_tag"
else
    here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
fi
[ -f "$here/VERSION" ] || die "not a packaged artifact: $here/VERSION is missing (build one with cargo xtask package)"
[ -f "$here/TARGET" ] || die "artifact is incomplete: $here/TARGET is missing"
[ -f "$here/SHA256SUMS" ] || die "artifact is incomplete: $here/SHA256SUMS is missing"
version=$(cat "$here/VERSION")
target=$(cat "$here/TARGET")
[ -n "$version" ] || die "artifact has an empty VERSION"
[ -n "$target" ] || die "artifact has an empty TARGET"

for name in bdroid bdroidd bdroid-rootd bdroid-shell bdroid-pointer bdroid-desktop; do
    [ -x "$here/bin/$name" ] || die "artifact is incomplete: $here/bin/$name is missing or not executable"
done
[ -d "$here/share/applications" ] || die "artifact is incomplete: share/applications is missing"
[ -d "$here/share/icons/hicolor" ] || die "artifact is incomplete: share/icons/hicolor is missing"

command -v sha256sum >/dev/null 2>&1 || die "sha256sum is required (coreutils)"
(cd "$here" && sha256sum -c --quiet SHA256SUMS) || die "artifact checksum verification failed"

reported=$("$here/bin/bdroid" --version 2>/dev/null | awk 'NR == 1 { print $2 }') || true
[ "$reported" = "$version" ] || die "packaged bdroid reports '${reported:-no version}', expected $version (wrong artifact for this host?)"

if [ "$check_only" -eq 1 ]; then
    echo "artifact: ok (bdroid $version, $target)"
    exit 0
fi

command -v install >/dev/null 2>&1 || die "install is required (coreutils)"
command -v tar >/dev/null 2>&1 || die "tar is required to extract runtime bundles"
command -v systemctl >/dev/null 2>&1 || die "systemd is required; install a systemd host first"

# Re-exec through pkexec only when the target is not writable by this user. A staging
# prefix under /tmp must stay usable without root.
writable() {
    dir=$1
    while [ ! -e "$dir" ]; do
        parent=$(dirname -- "$dir")
        [ "$parent" = "$dir" ] && break
        dir=$parent
    done
    [ -w "$dir" ]
}

if [ "$(id -u)" -ne 0 ] && ! writable "$prefix/bin"; then
    command -v pkexec >/dev/null 2>&1 || die "run as root or install polkit (pkexec)"
    set --
    [ "$prefix" != "/usr" ] && set -- "$@" --prefix "$prefix"
    [ "$with_desktop" -eq 0 ] && set -- "$@" --no-desktop
    self=$here/install.sh
    [ -f "$self" ] || self=$here/$(basename -- "$0")
    exec pkexec "$self" "$@"
fi

bin_dir=$prefix/bin
lib_dir=$prefix/lib/bdroid
share_dir=$prefix/share
doc_dir=$share_dir/doc/bdroid
install -d -m 0755 "$bin_dir" "$lib_dir" "$doc_dir"
binaries="bdroid bdroidd bdroid-rootd bdroid-shell bdroid-pointer"
if [ "$with_desktop" -eq 1 ]; then
    binaries="$binaries bdroid-desktop"
    install -d -m 0755 "$share_dir/applications" "$share_dir/icons/hicolor"
fi

for name in $binaries; do
    temporary=$bin_dir/.$name.new.$$
    install -m 0755 "$here/bin/$name" "$temporary"
    mv -f "$temporary" "$bin_dir/$name"
done

if [ "$with_desktop" -eq 1 ]; then
    cp -R "$here/share/applications/." "$share_dir/applications/"
    cp -R "$here/share/icons/hicolor/." "$share_dir/icons/hicolor/"
else
    # A reinstall with --no-desktop must not leave the previous launcher behind.
    rm -f "$bin_dir/bdroid-desktop" \
        "$share_dir/applications/dev.bdroid.desktop.desktop" \
        "$share_dir/applications/bdroid-shell.desktop"
    rm -f "$share_dir"/icons/hicolor/*/apps/dev.bdroid.desktop.* \
        "$share_dir"/icons/hicolor/*/apps/bdroid-shell.*
fi

if [ -f "$here/share/doc/install.md" ]; then
    install -m 0644 "$here/share/doc/install.md" "$doc_dir/install.md"
fi
if [ -f "$here/LICENSE" ]; then
    install -m 0644 "$here/LICENSE" "$doc_dir/LICENSE"
fi

sha256() {
    sha256sum "$1" | cut -d' ' -f1
}

{
    echo "schema_version = 1"
    echo "version = \"$version\""
    echo "target = \"$target\""
    echo
    echo "[binaries]"
    for name in $binaries; do
        echo "$name = \"$(sha256 "$bin_dir/$name")\""
    done
} >"$lib_dir/manifest.toml.tmp"
mv -f "$lib_dir/manifest.toml.tmp" "$lib_dir/manifest.toml"

# rootd keeps its RPC schema in memory; a replaced binary must be restarted or the
# daemon keeps reading the previous field set after an upgrade. Running guests
# survive: the unit uses KillMode=process and the new rootd re-adopts them.
if [ "$prefix" = "/usr" ]; then
    if systemctl is-active --quiet bdroid-rootd.service; then
        systemctl restart bdroid-rootd.service
    fi
    # The user daemon also keeps the replaced binary mapped. Restart it for the user who
    # invoked pkexec/sudo; try-restart leaves a stopped unit alone.
    uid=${PKEXEC_UID:-${SUDO_UID:-}}
    if [ -n "$uid" ] && [ -d "/run/user/$uid" ] && command -v runuser >/dev/null 2>&1; then
        name=$(id -nu "$uid" 2>/dev/null) || name=""
        if [ -n "$name" ]; then
            runuser -u "$name" -- env \
                XDG_RUNTIME_DIR="/run/user/$uid" \
                DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$uid/bus" \
                systemctl --user try-restart bdroidd.service >/dev/null 2>&1 || true
        fi
    fi
fi

echo "installed bdroid $version ($target) under $prefix"
for name in $binaries; do
    echo "  $bin_dir/$name"
done
if [ "$with_desktop" -eq 1 ]; then
    echo "  $share_dir/applications/dev.bdroid.desktop.desktop"
    echo "  $share_dir/applications/bdroid-shell.desktop"
fi
echo "  $lib_dir/manifest.toml"
run_setup() {
    uid=${PKEXEC_UID:-${SUDO_UID:-}}
    if [ -n "$uid" ] && [ -d "/run/user/$uid" ] && command -v runuser >/dev/null 2>&1; then
        name=$(id -nu "$uid" 2>/dev/null) || name=""
        home=$(getent passwd "$uid" 2>/dev/null | cut -d: -f6)
        [ -n "$home" ] || home="/home/$name"
        if [ -n "$name" ]; then
            runuser -u "$name" -- env \
                HOME="$home" \
                XDG_RUNTIME_DIR="/run/user/$uid" \
                DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$uid/bus" \
                "$bin_dir/bdroid" setup --install-deps
            return
        fi
    fi
    "$bin_dir/bdroid" setup --install-deps
}

if [ "$prefix" = "/usr" ]; then
    answer=""
    if [ -r /dev/tty ]; then
        printf 'Setup with dependencies? [Y/n] ' > /dev/tty
        IFS= read -r answer < /dev/tty || answer=n
    else
        echo "install.sh: no terminal; setup skipped" >&2
        answer=n
    fi
    case $answer in
        ""|[yY]*)
            if ! run_setup; then
                echo "install.sh: bdroid is installed, but setup did not finish" >&2
                echo "install.sh: fix the error above, then run: bdroid setup --install-deps" >&2
                exit 1
            fi
            echo "next: bdroid doctor"
            ;;
        *)
            echo "setup skipped; bdroid is installed. Run \`bdroid setup --install-deps\` when ready."
            ;;
    esac
else
    echo "note: staged under $prefix; host setup still uses the /usr layout"
fi
