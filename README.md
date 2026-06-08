# clautris·gl

Minimalistisches Tetris — gleiche Neon-Optik und gleicher synthetisierter Techno-Sound in zwei Varianten:

- **`src/` (Rust)** — Terminal-Version. Gleiche Optik wie die GL-Variante (Truecolor-Halbblöcke ▀, additiver Glow-Halo, animierter Regenbogen-Hintergrund) und derselbe, über die Zeit variierende Techno-Loop plus fettere SFX — synthetisiert über `cpal` auf einem eigenen Audio-Thread (kein GIL → flüssig und knackfrei).
- **`index.html`** — Browser-Version, gerendert mit echtem WebGL, vertont über die Web Audio API.

## Spielen — Terminal (Rust)

```sh
cargo run --release          # baut und startet
# oder: cargo build --release && ./target/release/clautris
```

Truecolor-Terminal (`COLORTERM=truecolor`, z. B. iTerm2 / Terminal.app / Kitty) und mind. **50×24** Zeichen empfohlen; größer = größeres Brett. `--no-audio` startet stumm; ohne erreichbares Audiogerät läuft das Spiel automatisch lautlos. `cargo run --release -- --selftest` rendert headless ein paar Frames und prüft die Audio-Engine.

### Terminal-Steuerung

| Taste | Aktion | Taste | Aktion |
|-------|--------|-------|--------|
| ← / → | bewegen | M | Sound an/aus |
| ↑ | drehen | + / − | lauter / leiser |
| ↓ | soft drop | B | Hintergrund: animiert → fix → aus |
| Space | hard drop | C | Farb-Palette wechseln |
| P | Pause | G | Block-Glow an/aus |
| Q / Ctrl-C | beenden | | |

## Spielen — Browser

`index.html` im Browser öffnen und eine Taste drücken (Browser starten den Sound erst nach einer Nutzer-Geste).

## Features

- **WebGL-Rendering**: Neon-Palette mit additivem Glow-Halo pro Block, bevelte Solid-Blöcke, Line-Clear-Blitz
- **Web Audio (komplett synthetisiert, keine Dateien)**: durchlaufender Techno-Loop (Kick, Hi-Hats, Sägezahn-Bass, Square-Lead) + SFX für move/rotate/drop/clear/level-up/game-over
- 7-Bag-Randomizer, Ghost-Piece, Wall-Kick-Rotation, Soft-/Hard-Drop, Level-/Speed-Progression
- Animierter, knallbunter Hintergrund und HUD ganz ohne Build-Step

## Steuerung — Browser

| Taste | Aktion |
|-------|--------|
| ← / → | bewegen |
| ↑ | drehen |
| ↓ | soft drop |
| Space | hard drop |
| P | Pause |
| M | Mute |
