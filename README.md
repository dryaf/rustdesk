# RustDesk LAN — LAN-only remote desktop

**This is a LAN-only version of RustDesk for Linux, Windows, and macOS.**
Connect directly to another computer on your local network using its private IP
address. This fork does not use RustDesk ID servers, relay servers, or cloud accounts.

**Upgrade both computers together.** Use matching builds of `v1.5.5-lan.5`
from [LAN releases](https://github.com/dryaf/rustdesk/releases) when available,
or build this source on both devices. LAN builds through `v1.5.5-lan.3` and
upstream RustDesk cannot connect using this fork's encrypted LAN protocol.

1. Leave the Mac on **Client only**. On the PC, open **Settings → Security**,
   unlock the settings and set **LAN mode** to **Host only** or **Client and host**.
   Configure a password and run the host service. A running service by itself
   no longer enables incoming access.
2. On the PC, click the list icon beside **LAN IP** to see **LAN addresses** and
   the host fingerprint. Enter the PC's address on the Mac.
3. Before clicking **Continue** on the Mac, compare the entire fingerprint with
   the PC's. The Mac remembers it for that address and port and refuses a changed
   key. See [encrypted sessions](docs/LAN_ONLY.md#encrypted-sessions).

Use a directly connected Ethernet or Wi-Fi subnet. The default port is TCP
**21118** and optional discovery uses UDP **21119**. Allow only the required
ports from your LAN in the host firewall. You can enter a custom port as
`192.168.1.20:22118`.

To use WireGuard or another [supported VPN](docs/LAN_ONLY.md#optional-vpn-access),
enable **Settings → Security → Allow direct connections over VPN** on both
computers. Connect to the host's private VPN IP. Discovery stays on the LAN.

For unattended access, open **Settings → Security → Unlock Security Settings**
on the host. Under **Password**, select **Accept sessions via password**, set a
permanent password and leave **Only allow connection if RustDesk window is open**
unchecked. Upgrades keep your previous choice.

On supported Wayland hosts, the installed Linux LAN service uses DRM screen
capture by default. With one active monitor, you can connect and control it
without approving a screen picker on the PC. See
[Linux unattended access](docs/LAN_ONLY.md#linux-unattended-access) for
permissions and hardware limitations.

**Deny LAN discovery** disables scans and replies. You can still enter the
host's address directly.

ID servers, relays, NAT/STUN/WebRTC negotiation, HTTP services, account sync,
automatic updates, downloads, Telegram, and remote avatars are removed or
unavailable. Connections accept literal private, link-local, or loopback IPs;
hostnames and public IPs are rejected before connecting. Existing proxy and server
settings cannot enable external connections.

Run `./build-lan.sh --setup` once, then `./build-lan.sh` to build the Flutter
desktop app for the current machine. Setup installs Flutter locally and uses
`sudo apt-get` for Debian/Ubuntu build packages. Run the commands separately on
Linux and on your Mac; macOS needs its native prerequisites installed first.
See [build setup](docs/LAN_ONLY.md#building) for details.

On macOS, use `./build-lan-macos.sh --setup`, then `./build-lan-macos.sh` and
`./install-lan-macos.sh`. Setup installs the native dependencies with Homebrew
and prepares local Flutter, vcpkg and Intel NASM. Install Xcode and Rust first.
The installer copies the signed app to `/Applications/RustDesk.app` using sudo.
See [macOS setup](docs/LAN_ONLY.md#macos-prerequisites) and
[macOS installation](docs/LAN_ONLY.md#installing-on-macos) for details.

The [LAN macOS workflow](.github/workflows/lan-macos.yml) builds and tests separate
Apple Silicon and Intel apps on GitHub's Mac runners. It packages ad-hoc-signed
ZIPs and SHA-256 checksums; see [macOS CI builds](docs/LAN_ONLY.md#macos-ci-builds).

Windows x86_64 builds use `build-lan-windows.ps1` and the dedicated
[LAN Windows workflow](.github/workflows/lan-windows.yml). See
[Windows builds](docs/LAN_ONLY.md#windows-x86_64) for the native prerequisites
and ZIP layout.

After the Linux release build, run `./install-lan.sh` from your desktop terminal.
It installs the bundle under `/usr/local/lib/rustdesk-lan`, adds the
`rustdesk-lan` command and a **RustDesk LAN** app-menu entry, and pins it to the
GNOME/Ubuntu dock. It also installs the systemd unit required by **Run service**;
click that button to run the service and enable it at boot. Set the LAN mode separately.
It asks for sudo when copying system files. See
[Linux installation](docs/LAN_ONLY.md#installing-on-ubuntu) for options.

See [LAN-only implementation and verification](docs/LAN_ONLY.md) for scope,
limitations, and the regression surface.

## Upstream reference

The remaining sections retain upstream project information, legacy build notes,
and screenshots. Use the LAN build instructions above for this fork; upstream
server, account, and Internet-connection features do not apply.

<p align="center">
  <img src="res/logo-header.svg" alt="RustDesk - Your remote desktop"><br>
  <a href="#raw-steps-to-build">Build</a> •
  <a href="#how-to-build-with-docker">Docker</a> •
  <a href="#file-structure">Structure</a> •
  <a href="#screenshots">Screenshots</a><br>
  [<a href="docs/README-UA.md">Українська</a>] | [<a href="docs/README-CS.md">česky</a>] | [<a href="docs/README-ZH.md">中文</a>] | [<a href="docs/README-HU.md">Magyar</a>] | [<a href="docs/README-ES.md">Español</a>] | [<a href="docs/README-FA.md">فارسی</a>] | [<a href="docs/README-FR.md">Français</a>] | [<a href="docs/README-DE.md">Deutsch</a>] | [<a href="docs/README-PL.md">Polski</a>] | [<a href="docs/README-ID.md">Indonesian</a>] | [<a href="docs/README-FI.md">Suomi</a>] | [<a href="docs/README-ML.md">മലയാളം</a>] | [<a href="docs/README-BN.md">বাংলা</a>] | [<a href="docs/README-JP.md">日本語</a>] | [<a href="docs/README-NL.md">Nederlands</a>] | [<a href="docs/README-IT.md">Italiano</a>] | [<a href="docs/README-RU.md">Русский</a>] | [<a href="docs/README-PTPT.md">Português (Portugal)</a>] | [<a href="docs/README-PTBR.md">Português (Brasil)</a>] | [<a href="docs/README-EO.md">Esperanto</a>] | [<a href="docs/README-KR.md">한국어</a>] | [<a href="docs/README-AR.md">العربي</a>] | [<a href="docs/README-VN.md">Tiếng Việt</a>] | [<a href="docs/README-DA.md">Dansk</a>] | [<a href="docs/README-GR.md">Ελληνικά</a>] | [<a href="docs/README-TR.md">Türkçe</a>] | [<a href="docs/README-NO.md">Norsk</a>] | [<a href="docs/README-RO.md">Română</a>] | [<a href="docs/README-KA.md">ქართული</a>]<br>
  <b>We need your help to translate this README, <a href="https://github.com/rustdesk/rustdesk/tree/master/src/lang">RustDesk UI</a> and <a href="https://github.com/rustdesk/doc.rustdesk.com">RustDesk Doc</a> to your native language</b>
</p>

> [!Caution]
> **Misuse Disclaimer:** <br>
> The developers of RustDesk do not condone or support any unethical or illegal use of this software. Misuse, such as unauthorized access, control or invasion of privacy, is strictly against our guidelines. The authors are not responsible for any misuse of the application.


Upstream community: [Discord](https://discord.gg/nDceKgxnkV) | [Twitter](https://twitter.com/rustdesk) | [Reddit](https://www.reddit.com/r/rustdesk) | [YouTube](https://www.youtube.com/@rustdesk)

This fork is based on [RustDesk](https://github.com/rustdesk/rustdesk), an open-source
remote desktop application written in Rust.

![image](https://user-images.githubusercontent.com/71636191/171661982-430285f0-2e12-4b1d-9957-4a58e375304d.png)

RustDesk welcomes contribution from everyone. See [CONTRIBUTING.md](docs/CONTRIBUTING.md) for help getting started.

[**FAQ**](https://github.com/rustdesk/rustdesk/wiki/FAQ)

## Dependencies

Desktop versions use Flutter or Sciter (deprecated) for GUI. This tutorial is for Sciter only, since it is easier and more friendly to start. Check out our [CI](https://github.com/rustdesk/rustdesk/blob/master/.github/workflows/flutter-build.yml) for building the Flutter version.

Please download Sciter dynamic library yourself.

[Windows](https://raw.githubusercontent.com/c-smile/sciter-sdk/master/bin.win/x64/sciter.dll) |
[Linux](https://raw.githubusercontent.com/c-smile/sciter-sdk/master/bin.lnx/x64/libsciter-gtk.so) |
[macOS](https://raw.githubusercontent.com/c-smile/sciter-sdk/master/bin.osx/libsciter.dylib)

## Raw Steps to build

- Prepare your Rust development env and C++ build env

- Install [vcpkg](https://github.com/microsoft/vcpkg), and set `VCPKG_ROOT` env variable correctly

  - Windows: vcpkg install libvpx:x64-windows-static libyuv:x64-windows-static opus:x64-windows-static aom:x64-windows-static
  - Linux/macOS: vcpkg install libvpx libyuv opus aom

- run `cargo run`

## [Build](https://rustdesk.com/docs/en/dev/build/)

## How to Build on Linux

### Ubuntu 18 (Debian 10)

```sh
sudo apt install -y zip g++ gcc git curl wget nasm yasm libgtk-3-dev clang libxcb-randr0-dev libxdo-dev \
        libxfixes-dev libxcb-shape0-dev libxcb-xfixes0-dev libasound2-dev libpulse-dev cmake make \
        libclang-dev ninja-build libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev
```

### openSUSE Tumbleweed

```sh
sudo zypper install gcc-c++ git curl wget nasm yasm gcc gtk3-devel clang libxcb-devel libXfixes-devel cmake alsa-lib-devel gstreamer-devel gstreamer-plugins-base-devel xdotool-devel
```

### Fedora 28 (CentOS 8)

```sh
sudo yum -y install gcc-c++ git curl wget nasm yasm gcc gtk3-devel clang libxcb-devel libxdo-devel libXfixes-devel pulseaudio-libs-devel cmake alsa-lib-devel gstreamer1-devel gstreamer1-plugins-base-devel
```

### Arch (Manjaro)

```sh
sudo pacman -Syu --needed unzip git cmake gcc curl wget yasm nasm zip make pkg-config clang gtk3 xdotool libxcb libxfixes alsa-lib pipewire
```

### Install vcpkg

```sh
git clone https://github.com/microsoft/vcpkg
cd vcpkg
git checkout 2023.04.15
cd ..
vcpkg/bootstrap-vcpkg.sh
export VCPKG_ROOT=$HOME/vcpkg
vcpkg/vcpkg install libvpx libyuv opus aom
```

### Fix libvpx (For Fedora)

```sh
cd vcpkg/buildtrees/libvpx/src
cd *
./configure
sed -i 's/CFLAGS+=-I/CFLAGS+=-fPIC -I/g' Makefile
sed -i 's/CXXFLAGS+=-I/CXXFLAGS+=-fPIC -I/g' Makefile
make
cp libvpx.a $HOME/vcpkg/installed/x64-linux/lib/
cd
```

### Build

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
source $HOME/.cargo/env
git clone --recurse-submodules https://github.com/rustdesk/rustdesk
cd rustdesk
mkdir -p target/debug
wget https://raw.githubusercontent.com/c-smile/sciter-sdk/master/bin.lnx/x64/libsciter-gtk.so
mv libsciter-gtk.so target/debug
VCPKG_ROOT=$HOME/vcpkg cargo run
```

## How to build with Docker

Begin by cloning the repository and building the Docker container:

```sh
git clone https://github.com/rustdesk/rustdesk
cd rustdesk
git submodule update --init --recursive
docker build -t "rustdesk-builder" .
```

Then, each time you need to build the application, run the following command:

```sh
docker run --rm -it -v $PWD:/home/user/rustdesk -v rustdesk-git-cache:/home/user/.cargo/git -v rustdesk-registry-cache:/home/user/.cargo/registry -e PUID="$(id -u)" -e PGID="$(id -g)" rustdesk-builder
```

Note that the first build may take longer before dependencies are cached, subsequent builds will be faster. Additionally, if you need to specify different arguments to the build command, you may do so at the end of the command in the `<OPTIONAL-ARGS>` position. For instance, if you wanted to build an optimized release version, you would run the command above followed by `--release`. The resulting executable will be available in the target folder on your system, and can be run with:

```sh
target/debug/rustdesk
```

Or, if you're running a release executable:

```sh
target/release/rustdesk
```

Please ensure that you run these commands from the root of the RustDesk repository, or the application may not find the required resources. Also note that other cargo subcommands such as `install` or `run` are not currently supported via this method as they would install or run the program inside the container instead of the host.

## File Structure

- **[libs/hbb_common](https://github.com/rustdesk/hbb_common)**: config, tcp/udp wrapper, and some other utility functions shared with the server
- **[libs/base](https://github.com/rustdesk/rustdesk/tree/master/libs/base)**: protobuf, fs functions for file transfer, keyboard and platform code used only by this app
- **[libs/scrap](https://github.com/rustdesk/rustdesk/tree/master/libs/scrap)**: screen capture and video codecs
- **[libs/enigo](https://github.com/rustdesk/rustdesk/tree/master/libs/enigo)**: platform specific keyboard/mouse control
- **[libs/clipboard](https://github.com/rustdesk/rustdesk/tree/master/libs/clipboard)**: file copy and paste implementation for Windows, Linux, macOS.
- **[src/ui](https://github.com/rustdesk/rustdesk/tree/master/src/ui)**: obsolete Sciter UI (deprecated)
- **[src/server](https://github.com/rustdesk/rustdesk/tree/master/src/server)**: audio/clipboard/input/video services, and network connections
- **[src/client.rs](https://github.com/rustdesk/rustdesk/tree/master/src/client.rs)**: start a peer connection
- **[src/rendezvous_mediator.rs](https://github.com/rustdesk/rustdesk/tree/master/src/rendezvous_mediator.rs)**: Communicate with [rustdesk-server](https://github.com/rustdesk/rustdesk-server), wait for remote direct (TCP hole punching) or relayed connection
- **[src/platform](https://github.com/rustdesk/rustdesk/tree/master/src/platform)**: platform specific code
- **[flutter](https://github.com/rustdesk/rustdesk/tree/master/flutter)**: Flutter code for desktop and mobile

## Screenshots

![Connection Manager](https://github.com/rustdesk/rustdesk/assets/28412477/db82d4e7-c4bc-4823-8e6f-6af7eadf7651)

![Connected to a Windows PC](https://github.com/rustdesk/rustdesk/assets/28412477/9baa91e9-3362-4d06-aa1a-7518edcbd7ea)

![File Transfer](https://github.com/rustdesk/rustdesk/assets/28412477/39511ad3-aa9a-4f8c-8947-1cce286a46ad)

![TCP Tunneling](https://github.com/rustdesk/rustdesk/assets/28412477/78e8708f-e87e-4570-8373-1360033ea6c5)

