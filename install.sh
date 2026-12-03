#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Install a packaged blackdroid artifact. The target host needs no Rust toolchain.
#
#   ./install.sh                 install or update under /usr (asks for root through pkexec)
#   ./install.sh --no-desktop    install the daemon and CLI only
#   ./install.sh --desktop       re-add the launcher to a daemon-only install
#   ./install.sh --no-setup      install package files only; do not offer host setup
#   ./install.sh --check         verify the artifact without writing anything
#   ./install.sh --prefix DIR    stage under DIR (used by packaging tests)
#   ./install.sh --from-release  download the newest v* package release and install it
#   curl -fsSL .../install.sh | sh -s -- --from-release
#
# `bdroid setup` remains the only host-setup entry point. After installing package files this
# script offers that setup once; the setup pass then installs missing host packages, the
# GPU-matched runtime and (on NVIDIA) the AUR host stack. Images stay explicit until create.

set -eu

prefix=/usr
check_only=0
with_desktop=1
desktop_set=0
from_release=0
release_tag=""
tag_auto=0
with_setup=1

usage() {
    cat <<'EOF'
usage: ./install.sh [--check] [--prefix DIR] [--desktop|--no-desktop] [--no-setup] [--from-release [TAG]]
       curl -fsSL https://raw.githubusercontent.com/hateoff0/blackdroid/main/install.sh | sh -s -- --from-release [TAG]

  --check        verify SHA256SUMS and the packaged binary version, write nothing
  --prefix DIR   install under DIR instead of /usr (staging and packaging tests)
  --no-desktop   install the daemon and CLI only; skip the launcher, its desktop
                 entries and icons (bdroid-shell and bdroid-pointer stay)
  --desktop      re-add the launcher to an install that used --no-desktop
  --no-setup     install package files only; skip host setup even on a terminal
  --from-release [TAG]
                 download a GitHub release (default: the newest v* package release),
                 verify its SHA256, then install from the extracted artifact

Re-running the script updates an existing install in place. Without --desktop or
--no-desktop the component set already installed is kept. After installing under
/usr the script offers to run `bdroid setup`, which installs missing host packages,
the runtime matching the GPU and the AUR host pieces it can build. An update also
refreshes the units and the udev rule. Without a terminal the install fails unless
--no-setup is passed, so automation cannot mistake package files for a working host.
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
            [ "$desktop_set" -eq 1 ] && die "--desktop and --no-desktop are mutually exclusive"
            with_desktop=0
            desktop_set=1
            shift
            ;;
        --desktop)
            [ "$desktop_set" -eq 1 ] && die "--desktop and --no-desktop are mutually exclusive"
            with_desktop=1
            desktop_set=1
            shift
            ;;
        --no-setup)
            with_setup=0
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
        tag_auto=1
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

# The installed binary is the version ground truth; a staging prefix may hold another build.
# A broken binary falls back to the manifest install.sh wrote, so a failed update can still
# be recognised and repaired.
installed_version=""
if [ -x "$prefix/bin/bdroid" ]; then
    installed_version=$("$prefix/bin/bdroid" --version 2>/dev/null | awk 'NR == 1 { print $2 }') || true
fi
if [ -z "$installed_version" ] && [ -f "$prefix/lib/bdroid/manifest.toml" ]; then
    installed_version=$(sed -n 's/^version = "\([0-9A-Za-z._-]*\)"/\1/p' \
        "$prefix/lib/bdroid/manifest.toml" | head -n 1)
fi
case $installed_version in
    *[!0-9A-Za-z._-]*) installed_version="" ;;
esac

# Strictly newer, not equal. `sort -V` keeps 0.10.0 above 0.9.0.
version_gt() {
    [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n 1)" = "$1" ]
}

# Keep the component set an existing install chose. A daemon-only host must not grow a
# launcher just because the update used the default invocation.
if [ "$desktop_set" -eq 0 ] && [ -n "$installed_version" ] \
    && [ ! -e "$prefix/bin/bdroid-desktop" ]; then
    with_desktop=0
fi

# The newest release can be older than a pinned local install. Only the automatic
# `--from-release` choice refuses that downgrade; an explicit tag or artifact is the user's call.
if [ "$from_release" -eq 1 ] && [ "$tag_auto" -eq 1 ] && [ -n "$installed_version" ] \
    && version_gt "$installed_version" "$version"; then
    die "installed bdroid $installed_version is newer than the newest release $version; pass --from-release TAG explicitly to downgrade"
fi

if [ "$check_only" -eq 1 ]; then
    if [ -n "$installed_version" ]; then
        echo "installed: bdroid $installed_version under $prefix"
    else
        echo "installed: none under $prefix"
    fi
    echo "artifact: ok (bdroid $version, $target)"
    exit 0
fi

upgrade=0
if [ -n "$installed_version" ] && [ "$installed_version" != "$version" ]; then
    upgrade=1
    if version_gt "$installed_version" "$version"; then
        echo "install.sh: downgrading bdroid $installed_version -> $version" >&2
    else
        echo "install.sh: updating bdroid $installed_version -> $version"
    fi
elif [ -n "$installed_version" ]; then
    echo "install.sh: bdroid $version is already installed; reinstalling"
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
    if [ "$with_desktop" -eq 0 ]; then
        set -- "$@" --no-desktop
    elif [ "$desktop_set" -eq 1 ]; then
        set -- "$@" --desktop
    fi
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
    # The shell entry and icons belong to bdroid-shell, which this install keeps.
    rm -f "$bin_dir/bdroid-desktop" \
        "$share_dir/applications/dev.bdroid.desktop.desktop"
    rm -f "$share_dir"/icons/hicolor/*/apps/dev.bdroid.desktop.*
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
        # Do not abort the upgrade here: setup rewrites the unit and retries. A new binary
        # under an old unit can fail once and still be repaired by the forced setup pass.
        if ! systemctl restart bdroid-rootd.service; then
            echo "install.sh: warning: bdroid-rootd.service did not restart; setup will retry" >&2
        fi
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
    # install.sh already runs as root here (it re-execs through pkexec). Run the privileged
    # pass in this process: a pkexec started from a runuser session has no logind session,
    # so polkit cannot authenticate it ("No session for cookie") and setup fails. AUR work
    # is skipped in this pass and offered by the user pass below.
    #
    # Force on every /usr install, not only on a version change: a reinstall also replaces
    # the binaries, and a previous setup may have failed before it wrote the units. Setup is
    # idempotent, so repeating the pass only restores the files this artifact owns.
    set -- setup --yes --force --no-runtime
    if ! BDROID_NO_AUR=1 "$bin_dir/bdroid" "$@" </dev/tty; then
        return 1
    fi
    # Host files are in place. The user pass only offers AUR packages and provisions the
    # runtime, so setup sees a configured host and does not spawn pkexec again. The marker
    # also stops a second prompt when a required check (for example binder) is not fixable
    # by the privileged pass.
    BDROID_SETUP_ADMIN_DONE=1
    export BDROID_SETUP_ADMIN_DONE
    set -- setup --yes
    # Setup may ask about AUR packages. A `curl | sh` install has the script on stdin, so
    # hand it the terminal explicitly or the AUR offer reads "no terminal" and skips.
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
                BDROID_SETUP_ADMIN_DONE=1 \
                "$bin_dir/bdroid" "$@" </dev/tty
            return
        fi
    fi
    "$bin_dir/bdroid" "$@" </dev/tty
}

if [ "$prefix" = "/usr" ]; then
    if [ "$with_setup" -eq 0 ]; then
        echo "install.sh: package files are installed; host setup was skipped (--no-setup)" >&2
        if [ "$upgrade" -eq 1 ]; then
            echo "install.sh: units and udev are not refreshed; run: bdroid setup --force" >&2
        else
            echo "install.sh: run \`bdroid setup\` before the first instance" >&2
        fi
        exit 0
    fi
    answer=""
    if [ -r /dev/tty ]; then
        printf '\n' > /dev/tty
        if [ "$upgrade" -eq 1 ]; then
            printf 'Finish the update with `bdroid setup`? It refreshes units and udev. [Y/n] ' > /dev/tty
        else
            printf 'Set up the host now? `bdroid setup` installs missing packages, the GPU-matched runtime and the AUR host stack it can build. [Y/n] ' > /dev/tty
        fi
        IFS= read -r answer < /dev/tty || answer=n
    else
        # Package files alone are not a working host: do not let automation mistake this
        # for a completed install. --no-setup is the explicit package-only path.
        if [ "$upgrade" -eq 1 ]; then
            echo "install.sh: no terminal; the host was not refreshed" >&2
            echo "install.sh: run: bdroid setup --force" >&2
        else
            echo "install.sh: no terminal; the host was not set up" >&2
            echo "install.sh: run: bdroid setup" >&2
        fi
        exit 1
    fi
    case $answer in
        ""|[yY]*)
            if ! run_setup; then
                echo "install.sh: bdroid is installed, but setup did not finish" >&2
                if [ "$upgrade" -eq 1 ]; then
                    echo "install.sh: fix the error above, then run: bdroid setup --force" >&2
                else
                    echo "install.sh: fix the error above, then run: bdroid setup" >&2
                fi
                exit 1
            fi
            echo "next: bdroid doctor"
            if [ "$upgrade" -eq 1 ]; then
                echo "next: bdroid update check"
            fi
            ;;
        *)
            if [ "$upgrade" -eq 1 ]; then
                echo "setup skipped; package files are new. Run \`bdroid setup --force\` to refresh units and udev." >&2
                exit 1
            fi
            echo "setup skipped; bdroid is installed. Run \`bdroid setup\` when ready."
            ;;
    esac
else
    echo "note: staged under $prefix; host setup still uses the /usr layout"
fi
