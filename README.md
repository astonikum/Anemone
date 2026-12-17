# Anemone

**English** | [Русский](README.ru.md)

Anemone is an experimental VPN client for **VLESS and Trojan**. Import a subscription, choose a server, and follow the connection on a globe. Anemone uses Rust, Slint, and Xray-core on desktop and Android. The iOS client uses SwiftUI and LibXray.

![Anemone desktop with a server list, a route to Helsinki, and Proxy and TUN controls](docs/screenshots/desktop.png)

*The interface is currently in Russian. These screenshots use a demo profile and simulated traffic.*

## First connection

You need a subscription URL or a server link from your provider. Anemone does not include VPN service.

1. Click **+** and give the subscription a name.
2. Paste an HTTPS subscription URL or a single `vless://` or `trojan://` link into **Адрес подписки** (Subscription address). Click **Сохранить** (Save).
3. Select a server. On desktop, choose **Proxy** for apps that follow system proxy settings or **TUN** for system routing. TUN requires permission to change routes.
4. Click **Подключиться** (Connect). To stop, click **Отключиться** (Disconnect).

Drag the globe to rotate it. Double-click to reset the view. Blue marks your approximate location and pink marks the server. The arc appears when the session is running and both locations are known. Use `cli check` to verify internet access through a server.

## Compact layout

| Servers and latency | Traffic over the last minute | App and Xray logs |
|:---:|:---:|:---:|
| ![Searchable server list with TCP latency](docs/screenshots/mobile.png) | ![Session totals and a live speed chart](docs/screenshots/mobile-stats.png) | ![Searchable network events with a separate Xray tab](docs/screenshots/mobile-logs.png) |

## Subscriptions and routing

Desktop and Android support plain text, Base64 lists, and Xray JSON profiles with up to 500 supported addresses per subscription. The waveform button measures TCP latency. The circular arrow refreshes the subscription. Optional hourly refresh runs while the app is open.

When a profile contains multiple endpoints, Xray checks them in parallel against `https://www.gstatic.com/generate_204` and waits 15 seconds between rounds. New connections use the responsive endpoint with the lowest latency **within that profile**. Existing TCP connections cannot migrate. Before the first successful check, Xray tries the first endpoint.

| Transport | Supported options |
| --- | --- |
| TCP / RAW | Plain TCP or HTTP headers with hosts and paths |
| XHTTP / SplitHTTP | `auto`, `packet-up`, `stream-up`, `stream-one`, host, path and `extra` |
| WebSocket / HTTPUpgrade | Host and path |
| gRPC | Service name, authority, `gun` and `multi` modes |

REALITY works with TCP, XHTTP, and gRPC. TLS options include ALPN, certificate name verification, and SHA-256 pinning.

Routing rules apply on the next connection. Anemone evaluates blocks first, then forced VPN routes, direct exceptions, local networks, and the default route. In allowlist mode, unmatched traffic goes directly to the destination.

## Build from source

### macOS 13+ on Apple Silicon

Install Rust, Xcode with Icon Composer, and uv. From the repository root, run

```sh
bash package-mac.sh
```

The script verifies the Xray archive, builds and locally signs `target/Anemone.app`, and writes a DMG to `dist/`. Run `bash packaging/verify-mac.sh` to check the image and launch it with a clean profile.

### Windows and Linux

With Rust and the native build tools installed, run `cargo build --release --locked`. Place Xray-core 26.11.9 beside the executable in `target/release/` or on your `PATH`. On Windows the files are `anemone.exe` and `xray.exe`. Linux system proxy integration targets GNOME.

### Android ARM64

The build script targets macOS with Android SDK 36, NDK 27.1.12297006, and JDK 17.

```sh
rustup target add aarch64-linux-android
bash android/build.sh
```

The output is a debug-signed APK at `android/Anemone.apk`.

### iOS 16+

Run `bash ios/check.sh` to verify and unpack LibXray and type-check the Swift code. Open `ios/Anemone.xcodeproj` and configure signing for both targets, unique bundle IDs, and the Packet Tunnel capability. The extension ID must end in `.tunnel`. The iOS client supports manual import and server selection. It does not yet include automatic refresh or the Rust client's routing rules.

## Desktop CLI

Run `target/release/anemone cli` from the project directory, or use `Anemone.app/Contents/MacOS/anemone cli` inside the macOS bundle. The examples below assume the executable is on your `PATH`.

```sh
anemone cli list
anemone cli ping 1.1
anemone cli check 1.1
anemone cli connect 1.1 local
```

`1.1` means the first server in the first subscription. The `local` command prints the HTTP and SOCKS5 ports and leaves system proxy settings unchanged. Press Ctrl+C to stop.

| Command after `anemone cli` | Action |
| --- | --- |
| `add "Work"` | Read a subscription or server link from standard input. Keep credentials out of shell history. |
| `refresh` or `refresh 2` | Refresh all HTTPS subscriptions or just group 2. |
| `select 1.2` | Save the second server in group 1 as the default. |
| `ping all` or `check all` | Measure TCP latency or test HTTPS through isolated Xray instances. |
| `connect 1.1 proxy` or `connect 1.1 tun` | Start a foreground session with the selected mode. |
| `status` or `disconnect` | Check the profile lock or stop its session, including a GUI session. |
| `remove 2` | Delete subscription group 2. |

Desktop Proxy mode uses HTTP on `127.0.0.1:10809` and SOCKS5 with UDP on `127.0.0.1:10808`. The CLI and GUI share a profile. Close the GUI before editing that profile from the CLI to prevent stale settings from overwriting changes.

## Privacy and limitations

- **Credentials** are stored unencrypted in `~/.anemone/profile.json` on desktop. Keep the profile private. The Xray log may include IP addresses and visited domains. Redact logs before sharing.
- **Location** is estimated by IP at startup and before connecting by default. The app contacts ipinfo.io, then ipwho.is if the first request fails. An unknown server location may trigger an exit IP lookup after connecting. Disable **Определять по IP** under **Местоположение** to stop automatic lookups. You can enter coordinates manually.
- **Okoshko** subscriptions use a random installation ID sent only to `sub.okoshkovpn.com`. Importing on another device may count toward your provider's device limit.
- **Kill Switch** is experimental and off by default. Windows and Linux reject TUN sessions with Kill Switch enabled. macOS TUN uses PF and requires privileges. Check proxy and firewall settings after a crash. DNS leak protection has not been verified.

## Tests

```sh
cargo test --locked
cargo test --locked xray_transports -- --ignored
cargo test --locked xray_failover -- --ignored
```

The first command runs offline tests. The other two require the Xray executable. They validate transport configurations and simulate endpoint failure and recovery on loopback. Preview generation reads server names from the local profile, so use a separate demo profile for public screenshots.

## Credits

The globe uses Natural Earth 1:50m land data. See the licenses for [Lucide icons](ui/LICENSE-lucide) and [HatScripts Circle Flags](ui/flags/LICENSE). [Xray-core 26.11.9](https://github.com/XTLS/Xray-core/tree/v26.11.9) is distributed under MPL 2.0.
