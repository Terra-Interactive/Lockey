# Lockey

A mischievous little god who hides your Windows folders behind a password.

Developed by **Terra Interactive**, part of **Terra Media**.

Lockey packs a folder into a single encrypted `.lockey` file. Without the
password, nobody can see the contents or even the file names.

> **No password reset.** Forget the password and the folder is gone for good.
> Uninstalling Lockey does not delete your `.lockey` files, but you need Lockey
> (or anything that follows [FORMAT.md](FORMAT.md)) to open them again.

## Desktop app

- Drop a folder on the window (or right-click a folder → **Hide with Lockey**) to lock it.
- Double-click a `.lockey` file to reveal or peek inside.
- The installer registers `.lockey` and shows a warning on uninstall. A portable or
  dev build can register itself: **Set it up** on the home screen (per-user,
  HKCU, no admin). The entries point at whichever `Lockey` exe clicked it.

```powershell
cargo run -p lockey-app                 # dev build of the app
cd crates\lockey-app; npm install; npm run build   # installer in target\release\bundle\nsis
```

## CLI

```powershell
lockey lock   "D:\Foto Liburan"        # alias: hide   -> D:\Foto Liburan.lockey
lockey peek   "D:\Foto Liburan.lockey" # list contents, restore nothing
lockey unlock "D:\Foto Liburan.lockey" # alias: reveal -> D:\Foto Liburan
lockey info   "D:\Foto Liburan.lockey" # header only, no password
```

Lock and unlock are a toggle: a folder becomes a `.lockey` file and back, so
there's only ever one of the two. The original is only removed after the
`.lockey` file has been read back in full, and the `.lockey` only after the
folder is fully restored (`--keep` keeps it). Unlocking never overwrites: if a
folder with that name already exists, the restored copy is named
`Foto Liburan (2)`.

## How it works

- Random 256-bit master key; the password is turned into a wrapping key with
  Argon2id (64 MiB, 3 passes) and wraps the master key in a **key slot**.
- Folder → tar → zstd → XChaCha20-Poly1305 in 64 KiB authenticated chunks.
  Any flipped bit, truncation or appended data is detected.
- Details: [FORMAT.md](FORMAT.md).

## Layout

| Crate | What |
| --- | --- |
| `crates/lockey-core` | Format, crypto, seal/unseal/inspect |
| `crates/lockey-cli` | The `lockey` command |
| `crates/lockey-app` | Tauri v2 desktop app (`ui/` is plain HTML/CSS/JS, no bundler) |

```powershell
cargo test --workspace
cargo build --release   # target\release\lockey.exe
```

## Releasing

Releases are built by GitHub Actions ([.github/workflows/release.yml](.github/workflows/release.yml)).

1. Bump `version` under `[workspace.package]` in [Cargo.toml](Cargo.toml) (skip for the first release, 0.1.0), then commit and push.
2. Tag and push the tag. It must match that version:

   ```powershell
   git tag v0.1.0
   git push origin v0.1.0
   ```

3. The workflow tests, builds `Lockey_<version>_x64-setup.exe` and creates a **draft** release with it.
   Open the repo's **Releases** page, check the draft and click **Publish release**.

## Roadmap

1. ~~Core format and CLI (password slot)~~
2. ~~`.lockey` file association: double-click to open~~
3. ~~GUI (Tauri)~~
4. ~~Uninstall warning~~
5. Windows Hello slot and recovery key
6. Progress bar for big folders
7. App lock (later)
