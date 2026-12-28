# Grid — Bazzite / Linux Build & Packaging Handoff

When opening this project from **Bazzite**, everything is already configured to build the Linux browser binary and all-in-one GUI installer.

## Quick Build (in Bazzite)
Because Bazzite has an immutable host filesystem, build inside a Fedora `toolbox` or `distrobox`:

```bash
toolbox enter   # or: distrobox enter
sudo dnf install -y rust cargo gtk3-devel webkit2gtk4.1-devel libsoup3-devel pkg-config
chmod +x build-linux.sh
./build-linux.sh
```

## Outputs
`build-linux.sh` will compile `grid` and `grid-setup` in release mode and generate:
- `dist/GridSetup-linux-x86_64` — all-in-one themed GUI installer (embeds `grid`, detects `~/.config` & Flatpak `~/.var/app` browsers for bookmark import, creates `.desktop` shortcuts)
- `dist/Grid-linux-x86_64.tar.gz` — portable Linux archive (`grid`, `GridSetup`, `icon.png`)

## Notes for the Agent in Bazzite
- Verify `cargo test` passes on Linux.
- Ensure `dist/GridSetup-linux-x86_64` and `dist/Grid-linux-x86_64.tar.gz` are built cleanly, and test launching `GridSetup-linux-x86_64`.
- Keep the user's personal `profiles/` directory excluded from any packaged release.
