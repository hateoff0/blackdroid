#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Install a packaged blackdroid artifact. The target host needs no Rust toolchain.
#
#   ./install.sh                 install under /usr (asks for root through pkexec)
#   ./install.sh --check         verify the artifact without writing anything
#   ./install.sh --prefix DIR    stage under DIR (used by packaging tests)
#
# `bdroid setup` remains the only host-setup entry point; this script only installs
# the package files. Runtime bundles and images are separate admin-installed artifacts.

set -eu

prefix=/usr
check_only=0

usage() {
    cat <<'EOF'
usage: ./install.sh [--check] [--prefix DIR]

  --check        verify SHA256SUMS and the packaged binary version, write nothing
  --prefix DIR   install under DIR instead of /usr (staging and packaging tests)

The host setup is a separate step: run `bdroid setup --check`, then `bdroid setup`.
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

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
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
    exec pkexec "$here/$(basename -- "$0")" "$@"
fi

bin_dir=$prefix/bin
lib_dir=$prefix/lib/bdroid
share_dir=$prefix/share
doc_dir=$share_dir/doc/bdroid
install -d -m 0755 "$bin_dir" "$lib_dir" "$doc_dir" \
    "$share_dir/applications" "$share_dir/icons/hicolor"

for name in bdroid bdroidd bdroid-rootd bdroid-shell bdroid-pointer bdroid-desktop; do
    temporary=$bin_dir/.$name.new.$$
    install -m 0755 "$here/bin/$name" "$temporary"
    mv -f "$temporary" "$bin_dir/$name"
done

cp -R "$here/share/applications/." "$share_dir/applications/"
cp -R "$here/share/icons/hicolor/." "$share_dir/icons/hicolor/"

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
    for name in bdroid bdroidd bdroid-rootd bdroid-shell bdroid-pointer bdroid-desktop; do
        echo "$name = \"$(sha256 "$bin_dir/$name")\""
    done
} >"$lib_dir/manifest.toml.tmp"
mv -f "$lib_dir/manifest.toml.tmp" "$lib_dir/manifest.toml"

# rootd keeps its RPC schema in memory; a replaced binary must be restarted or the
# daemon keeps reading the previous field set after an upgrade. Running guests
# survive: the unit uses KillMode=process and the new rootd re-adopts them.
if [ "$prefix" = "/usr" ] && systemctl is-active --quiet bdroid-rootd.service; then
    systemctl restart bdroid-rootd.service
fi

echo "installed bdroid $version ($target) under $prefix"
echo "  $bin_dir/bdroid"
echo "  $bin_dir/bdroidd"
echo "  $bin_dir/bdroid-rootd"
echo "  $bin_dir/bdroid-shell"
echo "  $bin_dir/bdroid-desktop"
echo "  $share_dir/applications/dev.bdroid.desktop.desktop"
echo "  $share_dir/applications/bdroid-shell.desktop"
echo "  $lib_dir/manifest.toml"
if [ "$prefix" = "/usr" ]; then
    echo "next: bdroid setup --check"
    echo "next: bdroid setup"
    echo "next: bdroid doctor"
else
    echo "note: staged under $prefix; host setup still uses the /usr layout"
fi
