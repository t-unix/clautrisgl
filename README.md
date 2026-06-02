# clautris·gl

Minimalistisches Tetris in einer einzigen HTML-Datei — gerendert mit echtem WebGL, vertont über die Web Audio API.

## Spielen

`index.html` im Browser öffnen und eine Taste drücken (Browser starten den Sound erst nach einer Nutzer-Geste).

## Features

- **WebGL-Rendering**: Neon-Palette mit additivem Glow-Halo pro Block, bevelte Solid-Blöcke, Line-Clear-Blitz
- **Web Audio (komplett synthetisiert, keine Dateien)**: durchlaufender Techno-Loop (Kick, Hi-Hats, Sägezahn-Bass, Square-Lead) + SFX für move/rotate/drop/clear/level-up/game-over
- 7-Bag-Randomizer, Ghost-Piece, Wall-Kick-Rotation, Soft-/Hard-Drop, Level-/Speed-Progression
- Animierter, knallbunter Hintergrund und HUD ganz ohne Build-Step

## Steuerung

| Taste | Aktion |
|-------|--------|
| ← / → | bewegen |
| ↑ | drehen |
| ↓ | soft drop |
| Space | hard drop |
| P | Pause |
| M | Mute |
