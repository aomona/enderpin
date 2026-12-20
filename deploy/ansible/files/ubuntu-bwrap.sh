#!/bin/sh
# Run as root on Ubuntu hosts. Only manage Enderpin's own AppArmor attachment.
set -eu
case "$1" in
    /usr/bin/bwrap|/usr/local/bin/bwrap) binary=$1 ;;
    *) echo "Unexpected bubblewrap path" >&2; exit 1 ;;
esac
profile=/etc/apparmor.d/enderpin-bwrap
loaded=/sys/kernel/security/apparmor/profiles
test -r "$loaded" || { echo "Cannot inspect AppArmor profiles" >&2; exit 1; }
expected=$(mktemp)
trap 'rm -f "$expected"' EXIT
cat >"$expected" <<PROFILE
abi <abi/4.0>,
include <tunables/global>
profile enderpin-bwrap $binary flags=(unconfined) {
  userns,
}
PROFILE
if [ -L "$profile" ] || { [ -e "$profile" ] && ! cmp -s "$expected" "$profile"; }; then
    echo "Review custom $profile before continuing; refusing to overwrite it" >&2
    exit 1
fi

# Two profiles attached to /usr/bin/bwrap break namespace setup on Ubuntu 26.04.
if [ "$binary" = /usr/bin/bwrap ] && grep -q '^bwrap (enforce)$' "$loaded"; then
    if grep -q '^enderpin-bwrap ' "$loaded"; then
        test -f "$profile" || { echo "Unmanaged enderpin-bwrap profile is loaded" >&2; exit 1; }
        apparmor_parser -R "$profile"
    fi
    if [ -f "$profile" ]; then
        rm -- "$profile"
        echo changed
    fi
    echo "Using Ubuntu's bubblewrap profile"
elif [ "$binary" = /usr/bin/bwrap ] && [ -e /etc/apparmor.d/bwrap-userns-restrict ]; then
    echo "Ubuntu bubblewrap profile is installed but not enforcing; check AppArmor" >&2
    exit 1
elif [ ! -f "$profile" ] || ! grep -q '^enderpin-bwrap ' "$loaded"; then
    install -m 0644 "$expected" "$profile"
    apparmor_parser -r "$profile"
    echo changed
fi

# Exercise the restricted path as an unprivileged user, before touching services.
runuser -u nobody -- "$binary" --unshare-all --unshare-user --disable-userns \
    --die-with-parent --new-session --cap-drop ALL --ro-bind /usr /usr \
    --symlink usr/bin /bin --symlink usr/lib /lib --symlink usr/lib64 /lib64 \
    --chdir / -- /usr/bin/true
