# MapFi server

The measurement server for [MapFi](https://github.com/Seemone/mapfi), an iPhone app that shows how fast your WiFi is in every part of your home.

The app finds this server on your network and downloads test data from it to measure the speed where you are standing. **You need both parts:**

- **Server (this repository):** one program, nothing else to install.
- **App:** [mapfi](https://github.com/Seemone/mapfi), Swift / SwiftUI, iOS 17 or later.

## Getting started

Run it on a computer connected to the router by cable if possible; otherwise the computer's own WiFi limits the result.

1. Download the server for your computer:

   | Computer | Download |
   |---|---|
   | Mac, Apple or Intel | [macOS](https://github.com/Seemone/mapfi-server/releases/latest/download/mapfi-server-macos-universal.tar.gz) |
   | Windows | [Windows](https://github.com/Seemone/mapfi-server/releases/latest/download/mapfi-server-windows-x86_64.zip) |
   | Linux, Intel/AMD | [Linux x86_64](https://github.com/Seemone/mapfi-server/releases/latest/download/mapfi-server-linux-x86_64.tar.gz) |
   | Linux, 64-bit ARM such as a Raspberry Pi | [Linux aarch64](https://github.com/Seemone/mapfi-server/releases/latest/download/mapfi-server-linux-aarch64.tar.gz) |

2. Unpack it, open a terminal in the new folder and start it:

   ```sh
   ./mapfi-server serve
   ```

   On Windows: `.\mapfi-server.exe serve`

Now open the app: the server appears in the list by itself. If it doesn't, type the computer's address and the port (8787 unless you changed it).

`mapfi-server selftest` checks that everything works on this computer and prints a JSON report. On Windows, see [the first start](docs/windows-first-run.md) for the firewall question.

## Settings

All optional. A command-line option wins over the environment variable, which wins over the config file.

| Option | Environment | Meaning |
|---|---|---|
| `--port` | `MAPFI_PORT` | TCP port, 8787 by default; 0 lets the system choose |
| `--name` | `MAPFI_NAME` | Name shown in the app |
| `--server-id` | `MAPFI_SERVER_ID` | Fixed identity, 32 lowercase hex characters |
| `--nic-mbps` | `MAPFI_NIC_MBPS` | Speed of the computer's network port, for information only |
| `--config` | `MAPFI_CONFIG` | Path of the config file |

## Security and privacy

The server has no login and answers anyone who can reach it, so run it on a network you trust and don't open its port to the Internet. It stores no client data or measurements and makes no Internet connections.

## Development

You need [Rust](https://rustup.rs) 1.85 or later. `cargo build --release` puts the program in `target/release`.

```sh
cargo test --workspace --locked
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
```

- One self-contained program: no system service, no administrator rights. Bonjour is answered in-process on every system.
- Portable: no fixed paths, no `/proc`, no calls to other programs.
- If UDP port 5353 is taken, it keeps serving and says so; the app can still connect by address.
- GitHub Actions builds and tests on Linux, macOS and Windows; the BSDs are best effort.

- [`SPEC.md`](SPEC.md): what the product does and why.
- [`INTERFACE.md`](INTERFACE.md): the binding contract between app and server. Both repositories keep an identical copy of both files; a protocol change must be made in both and raises `protocol`.
- `design`: requirements, decisions and the history of each change.

## Licence

[MIT](LICENSE)
