# Aurellia Viewer / Capture Tool

The viewer is a separate developer tool, not part of `aurellia_core`.

## Capture contract

The renderer produces numbered PNG frames:

`frame_000000.png ... frame_NNNNNN.png`

The capture layer owns frame timing and the encoder owns compression. FFmpeg is never part of authoritative game state.

## Profiles

| Profile | Size | Intended use |
|---|---:|---|
| 360p | 640x360 | fastest preview |
| 480p | 854x480 | lightweight preview |
| 720p | 1280x720 | default review |
| 1080p | 1920x1080 | fine-detail analysis |

30 FPS is the low-cost profile; 60 FPS is the normal motion-review profile. Automatic selection belongs to the interactive renderer because it requires actual frame-time measurements; the encoder itself remains deterministic.

## Future raylib integration

The optional raylib backend should load glTF/GLB through tinygltf, construct a disposable render scene, render into an offscreen framebuffer, and hand frames to the capture layer. GPU objects must never become persistent world state.
