<p align="center">
  <img src="assets/brand/origin.png" width="112" height="112" alt="Origin logo">
</p>
<h1 align="center">Origin</h1>
<p align="center">Find the original image, video frame or sound effect in your local media library.</p>

## Planned workflow

The editor adds a folder with photos, videos and standalone sound effects. Searching for *rain on a tin roof* in Images finds stills, Videos finds scenes and Sound Effects finds recordings to audition. A sound can also come from a video soundtrack. Each hit identifies the source file and, for timed media, the matching interval.

An editor has a cropped screenshot from an old export and several drives of original footage. They paste the screenshot into Origin. A result shows the matching frame, the file, the drive label and where to start playback. If several takes look alike, the editor can compare them side by side. If the drive is disconnected, the result shows which drive to reconnect.

The same index should answer a description like *a fishing boat passing under a bridge* or *thuyền đánh cá đi qua gầm cầu*. A local MCP client should be able to find the same moment and request a preview.

## Development

1. [Roadmap and first sprint](docs/ROADMAP.md) — scope, dependencies and acceptance criteria.
2. [Architecture proposal](docs/ARCHITECTURE.md) — index lifecycle, search, multilingual data and MCP.
3. [Evaluation plan](docs/EVALUATION.md) — test corpus, quality metrics and performance budgets.
4. [Desktop compatibility](docs/COMPATIBILITY.md) — Rust UI, target systems, software rendering and hardware tests.

The first experiments test whether screenshot matching identifies the right shot among similar takes and whether the same desktop UI works with and without GPU acceleration. All platforms are targets pending testing.
