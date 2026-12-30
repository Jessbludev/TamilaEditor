# Aurellia Viewer CLI

Standalone model inspection/capture utility for Aurellia. FFmpeg is kept outside the engine core.

## Commands

```sh
cmake -S tools/aurellia-viewer -B build-viewer
cmake --build build-viewer

./build-viewer/aurellia-viewer inspect model.glb
./build-viewer/aurellia-viewer encode frames --fps 60 --resolution 720p --output preview.mp4
```

Supported output profiles:

- 360p = 640x360
- 480p = 854x480
- 720p = 1280x720
- 1080p = 1920x1080

30/60 FPS are accepted. FFmpeg encodes the PNG sequence to H.264 MP4 with `yuv420p` and fast-start metadata.

## Architecture

`Model Viewer -> Frame Capture -> PNG sequence -> FFmpeg Encoder`

The viewer/render backend is intentionally independent from FFmpeg. A raylib backend can be enabled later with `AURELLIA_VIEWER_WITH_RAYLIB=ON` when raylib is installed.

The current portable CLI includes GLB header/metadata inspection and deterministic PNG-sequence encoding. It does not pretend to render a 3D model when a graphics backend is unavailable.
