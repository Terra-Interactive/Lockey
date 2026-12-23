<div align="center">

<img src="img/Lockey%203.png" alt="" height="96">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="img/Lockey%204.png">
  <img src="img/lockey-wordmark-dark.png" alt="Lockey" height="48">
</picture>

### Hide your folders behind a password, free and open source

[![Version](https://img.shields.io/badge/version-0.1.0-2f9b6c)](https://github.com/Terra-Interactive/Lockey/releases)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-lightgrey)](#download)
[![Built with Rust](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri-d9b45a)](#development)
[![Ko-fi](https://img.shields.io/badge/Ko--fi-support-ff5e5b?logo=ko-fi&logoColor=white)](https://ko-fi.com/varreladitya)

[Download](#download) · [Features](#features) · [How it works](#how-it-works) · [Development](#development) · [Contributing](#contributing) · [Support the project](#support-the-project)

</div>

---

**Lockey** is a folder lock for Windows, made by **Terra Interactive**, part of **Terra Media**. Hand it a folder and it disappears into a single encrypted `.lockey` file. Without the password nobody can open it, and nobody can even see the file names inside. Double-click the file, type the password, and the folder comes back.

There is no account and no server. Your files and your password never leave your computer.

<p align="center">
  <img src="img/screenshot.png" alt="Lockey's home screen: drop a folder to hide it" width="420">
</p>

> [!WARNING]
> **There is no password reset.** Lockey can't recover a forgotten password, and neither can anyone else. Forget it and the folder is gone for good.

> [!NOTE]
> Lockey is an **early release** (0.1.x). It works, but things may still change between releases. Keep a separate backup of anything you can't afford to lose.

## Contents

- [Features](#features)
- [Download](#download)
- [How it works](#how-it-works)
- [Development](#development)
- [Project structure](#project-structure)
- [Contributing](#contributing)
- [Support the project](#support-the-project)
- [Credits](#credits)
- [License](#license)

## Features

### Locking

- **Real encryption, not a hidden folder.** Contents are encrypted with XChaCha20-Poly1305. The key comes from your password through Argon2id, which makes guessing passwords slow and expensive.
- **Names stay secret too.** File and folder names are inside the encrypted part. Someone holding the `.lockey` file sees only its size.
- **Checked before anything is deleted.** After locking, Lockey reads the whole `.lockey` file back with your password. Only then does it remove the original folder.
- **A toggle, never duplicates.** Lock turns a folder into a `.lockey` file, and unlock turns it back. There's only ever one of the two.

### Opening

- **Double-click to open.** `.lockey` files open in Lockey. Reveal the folder, or **just peek** to list what's inside without restoring anything.
- **Tamper-proof.** If even one bit of a `.lockey` file is changed, cut off or added to, Lockey refuses to open it instead of restoring broken files.
- **Never overwrites.** If a folder with the same name already exists, the restored one is placed next to it as `Name (2)`.

### Windows integration

- **Drag and drop** a folder or a `.lockey` file onto the window.
- **Right-click a folder → Hide with Lockey** (under "Show more options" on Windows 11).
- **No admin rights needed.** Lockey installs for your Windows account only.
- **Uninstall warning.** The uninstaller reminds you that `.lockey` files stay on disk and need Lockey to open.

## Download

**Windows 10 and 11:** get `Lockey_<version>_x64-setup.exe` from [GitHub releases](https://github.com/Terra-Interactive/Lockey/releases). It is about 2 MB.

The installer is not code-signed yet, so Windows SmartScreen may show "Windows protected your PC". Choose **More info**, then **Run anyway**.

Uninstalling Lockey does not delete your `.lockey` files, but you need Lockey installed again to open them. Keep the installer somewhere safe.

## How it works

1. Lockey packs the folder with **tar** and compresses it with **zstd**.
2. It encrypts the result with a random 256-bit **master key**, using XChaCha20-Poly1305 in authenticated 64 KiB chunks.
3. Your password goes through **Argon2id** (64 MiB, 3 passes) to make a second key, which locks the master key. The locked master key is stored in the file's header in a **key slot**.

Key slots let a future version add other ways in, such as a recovery key or Windows Hello, without encrypting your data again. The full byte layout is published in [FORMAT.md](FORMAT.md), so any tool that follows it can open a `.lockey` file with the password, not just this app.

**What Lockey protects against:** someone opening, copying or reading your `.lockey` file, on your PC or anywhere else.

**What it doesn't:**

- An unlocked folder is an ordinary folder until you lock it again.
- On SSDs, Windows can't guarantee that deleted files are unrecoverable. For very sensitive data, also turn on BitLocker.
- A weak password. Lockey requires at least 10 characters and shows how strong yours is.

## Development

You need:

- [Rust](https://www.rust-lang.org/tools/install) (stable)
- Microsoft C++ Build Tools ("Desktop development with C++")
- [Node.js](https://nodejs.org) 22 or newer, only for the Tauri CLI that builds the installer
- WebView2, which is already part of Windows 10 and 11

```sh
git clone https://github.com/Terra-Interactive/Lockey.git
cd Lockey
cargo run -p lockey-app
```

| Command | What it does |
| :-- | :-- |
| `cargo run -p lockey-app` | Run the desktop app (debug build) |
| `cargo test --workspace` | Run all tests |
| `cargo clippy --workspace --all-targets -- -D warnings` | Lint, as CI does |
| `cargo run -p lockey-cli -- --help` | The `lockey` command line tool |
| `cd crates/lockey-app && npm install && npm run build` | Build the Windows installer into `target/release/bundle/nsis/` |
| `cd crates/lockey-app && npm run icons` | Regenerate app icons from `assets/icon-source.png` |

The release build uses LTO, so the first one takes several minutes.

### Command line

The command line tool isn't included in the installer yet; build it from source.

```powershell
lockey lock   "D:\Holiday Photos"          # alias: hide   -> D:\Holiday Photos.lockey
lockey peek   "D:\Holiday Photos.lockey"   # list contents, restore nothing
lockey unlock "D:\Holiday Photos.lockey"   # alias: reveal -> D:\Holiday Photos  (--keep keeps the file)
lockey info   "D:\Holiday Photos.lockey"   # header only, no password needed
```

### Releasing

Releases are built by GitHub Actions ([`.github/workflows/release.yml`](.github/workflows/release.yml)).

1. Bump `version` under `[workspace.package]` in [`Cargo.toml`](Cargo.toml), then commit and push.
2. Tag the commit with that version and push the tag:

   ```sh
   git tag v0.1.0
   git push origin v0.1.0
   ```

3. The workflow runs the tests, builds the installer and creates a **draft** release with it. Check the draft on the Releases page and click **Publish release**.

## Project structure

```text
crates/
  lockey-core/      the .lockey format: encryption, key slots, lock/unlock/peek
    src/format.rs     file header and key slots (see FORMAT.md)
    src/crypto.rs     Argon2id, key wrapping, chunked encrypted stream
    src/lib.rs        seal_folder, unseal, inspect
    tests/            round-trip, tampering and edge-case tests
  lockey-cli/       the `lockey` command
  lockey-app/       the desktop app (Tauri 2)
    src/commands.rs   what the UI can ask the app to do
    src/assoc.rs      .lockey file type and the right-click folder menu (HKCU)
    ui/               plain HTML, CSS and JavaScript, no bundler
    windows/hooks.nsh installer hooks (uninstall warning)
img/                logos, screenshot and QRIS
FORMAT.md           byte-level description of .lockey files
```

## Contributing

Bug reports, ideas and pull requests are welcome. Please [open an issue](https://github.com/Terra-Interactive/Lockey/issues) first for larger changes, so we can agree on the approach before you put time into it.

When you send a pull request:

- Keep it focused on one change.
- Run `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`; both should pass.
- Any change to how `.lockey` files are written must keep old files opening. Update [FORMAT.md](FORMAT.md) in the same pull request, and bump the format version if old readers can't handle the new files.
- Security issues: please don't open a public issue. Contact the maintainers privately first.

## Support the project

Lockey is free and will stay free. If it keeps your files safe and you would like to chip in, it is completely optional, and thank you!

**From anywhere:** donate on Ko-fi with a card or PayPal.

[![Support Lockey on Ko-fi](https://ko-fi.com/img/githubbutton_sm.svg)](https://ko-fi.com/varreladitya)

**In Indonesia:** scan this QRIS with any e-wallet or banking app (GoPay, OVO, DANA, ShopeePay, BCA, Mandiri, BNI, BRI and others).

<p align="center">
  <img src="img/qris.png" alt="QRIS for donations to Lockey" width="280">
</p>

Donations currently go to the developer's personal account, as Terra Interactive does not have its own account yet.

Prefer not to donate? Starring the repository, reporting bugs and telling friends about Lockey help just as much.

## Credits

Built with [Rust](https://www.rust-lang.org) and [Tauri](https://tauri.app).

Encryption comes from the [RustCrypto](https://github.com/RustCrypto) project (`chacha20poly1305`, `argon2`). Compression and packing use [`zstd`](https://github.com/gyscos/zstd-rs) and [`tar`](https://github.com/alexcrichton/tar-rs), and the command line uses [`clap`](https://github.com/clap-rs/clap).

## License

Lockey is released under the [MIT License](LICENSE).

© 2026 Terra Interactive, part of Terra Media
