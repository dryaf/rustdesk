#!/usr/bin/env bash
set -euo pipefail
trap 'echo "Linux packaging failed at line $LINENO: $BASH_COMMAND" >&2' ERR
umask 022

cd "$(dirname "${BASH_SOURCE[0]}")/../.."
case "$(uname -m)" in
    x86_64) arch=x64 ;;
    aarch64) arch=arm64 ;;
    *) echo "Unsupported architecture" >&2; exit 1 ;;
esac
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
bundle=flutter/build/linux/$arch/release/bundle
name=rustdesk-lan-$version-linux-$(uname -m)
release=$PWD/build/releases/linux
mkdir -p "$release"
stage=$(mktemp -d "$release/.package.XXXXXX")
trap 'rm -rf -- "$stage"' EXIT

test "$("$bundle/rustdesk" --version)" = "$version"
test -s "$bundle/lib/libdrmtap.so.0"
grep -qF enable-drm-display-wake "$bundle/lib/librustdesk.so"
grep -qF /usr/local/lib/rustdesk-lan/lib/libdrmtap.so.0 "$bundle/lib/librustdesk.so"
mkdir "$stage/$name"
cp -a --parents "$bundle" res/icon.png res/rustdesk.service install-lan.sh LICENCE "$stage/$name/"
tar -C "$stage" -czf "$stage/$name.tar.gz" "$name"
./install-lan.sh --destdir "$stage/install"
cd "$stage"
root=debian/rustdesk-lan
mkdir -p "$root/usr/lib/systemd/system" "$root/usr/share/doc/rustdesk-lan" "$root/usr/share/applications"
mv install/usr/local/lib/rustdesk-lan "$root/usr/lib/"
mv install/usr/local/bin "$root/usr/"
mv install/usr/local/share/pixmaps "$root/usr/share/"
mv install/usr/local/share/applications/*.desktop "$root/usr/share/applications/"
cp "$name/LICENCE" "$root/usr/share/doc/rustdesk-lan/copyright"
ln -sfn /usr/lib/rustdesk-lan/rustdesk "$root/usr/bin/rustdesk-lan"
sed -i 's|/usr/local/|/usr/|g' "$root"/usr/share/applications/*.desktop
sed 's|/usr/local/|/usr/|g' \
    install/etc/systemd/system/rustdesk.service > "$root/usr/lib/systemd/system/rustdesk.service"

cat > debian/control <<'EOF'
Source: rustdesk-lan
Section: net
Priority: optional
Maintainer: RustDesk LAN contributors <noreply@github.com>
Build-Depends: debhelper-compat (= 13)
Rules-Requires-Root: no

Package: rustdesk-lan
Architecture: any
Depends: ${shlibs:Depends}, ${misc:Depends}, systemd, procps
Conflicts: rustdesk
Description: Direct remote desktop for local networks
 Desktop client and optional host service with opt-in private VPN access.
EOF
cat > debian/changelog <<EOF
rustdesk-lan ($version${DEB_VERSION_SUFFIX:--2}) unstable; urgency=medium

  * Require encrypted sessions and enable unattended capture on supported Linux hosts.

 -- RustDesk LAN contributors <noreply@github.com>  $(date -R)
EOF
cat > debian/preinst <<'EOF'
#!/bin/sh
set -e
if [ "$1" = install ] || [ "$1" = upgrade ]; then
    if [ "$1" = install ] && [ -e /usr/lib/systemd/system/rustdesk.service ]; then
        echo "An existing RustDesk service is installed." >&2
        exit 1
    fi
    for path in /etc/systemd/system/rustdesk.service /usr/local/bin/rustdesk-lan /usr/local/share/applications/com.carriez.flutter_hbb.desktop; do
        if [ -e "$path" ] || [ -L "$path" ]; then
            echo "Existing installation at $path. Update manual LAN installations with install-lan.sh from the tar archive." >&2
            exit 1
        fi
    done
fi
#DEBHELPER#
EOF
export DEB_RULES_REQUIRES_ROOT=no
dh_installsystemd --no-enable --no-start rustdesk.service
dh_installdeb
# Before debhelper 13.25, --no-start could also suppress the removal hook (Debian #1079181).
if [[ ! -e "$root/DEBIAN/prerm" ]]; then
    cat > "$root/DEBIAN/prerm" <<'EOF'
#!/bin/sh
set -e
if [ "$1" = remove ] && [ -z "${DPKG_ROOT:-}" ] && [ -d /run/systemd/system ]; then
    deb-systemd-invoke stop rustdesk.service >/dev/null
fi
EOF
    chmod 755 "$root/DEBIAN/prerm"
fi
test -x "$root/DEBIAN/prerm"
dh_shlibdeps -l"$root/usr/lib/rustdesk-lan/lib"
dh_gencontrol
dh_md5sums
deb="rustdesk-lan_$(dpkg-parsechangelog -SVersion)_$(dpkg --print-architecture).deb"
dpkg-deb --build --root-owner-group "$root" "$deb"
dpkg-deb -x "$deb" verify
test "$(verify/usr/lib/rustdesk-lan/rustdesk --version)" = "$version"
test -s verify/usr/lib/rustdesk-lan/lib/libdrmtap.so.0
grep -qF /usr/lib/rustdesk-lan/lib/libdrmtap.so.0 verify/usr/lib/rustdesk-lan/lib/librustdesk.so
grep -qx 'ExecStart=/usr/lib/rustdesk-lan/rustdesk --service' verify/usr/lib/systemd/system/rustdesk.service
grep -qx 'ExecStopPost=-/usr/lib/rustdesk-lan/rustdesk --repair-privacy-mode' verify/usr/lib/systemd/system/rustdesk.service
sha256sum "$deb" > "$deb.sha256"
sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
mv "$deb" "$deb.sha256" "$name.tar.gz" "$name.tar.gz.sha256" "$release/"
printf 'Built %s/%s and %s.tar.gz\n' "$release" "$deb" "$name"
