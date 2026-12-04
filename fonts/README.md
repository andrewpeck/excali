Fonts embedded into the `excali` binary, matching the fonts Excalidraw ships.
Each font's license is in the `*-LICENSE*` file next to it.

| File | License | Source |
| --- | --- | --- |
| `Virgil-Regular.ttf` | OFL 1.1 | `packages/excalidraw/fonts/Virgil/*.woff2` in [excalidraw](https://github.com/excalidraw/excalidraw), converted to TTF |
| `Excalifont-Regular.ttf` | OFL 1.1 | `packages/excalidraw/fonts/Excalifont/*.woff2` (7 unicode-range subsets), converted and merged into one face |
| `CascadiaCode-Regular.ttf` | OFL 1.1 (Microsoft) | `packages/excalidraw/fonts/Cascadia/*.woff2`, converted |
| `ComicShanns-Regular.ttf` | MIT | `packages/excalidraw/fonts/ComicShanns/*.woff2` (4 subsets), converted and merged |
| `LilitaOne-Regular.ttf` | OFL 1.1 | `packages/excalidraw/fonts/Lilita/*.woff2` (2 subsets), converted and merged |
| `Nunito-Regular.ttf` | OFL 1.1 | `packages/excalidraw/fonts/Nunito/*.woff2` (5 subsets, weight 500), converted and merged |
| `LiberationSans-Regular.ttf` | OFL 1.1 | [liberation-fonts 2.1.5](https://github.com/liberationfonts/liberation-fonts) release, unmodified. (Excalidraw ships v1.05, which is GPLv2 + font exception, so the OFL 2.x release is used instead.) |

Conversion and merging was done with fontTools (`TTFont(...).flavor = None`,
`fontTools.merge.Merger`). Helvetica is not bundled; Excalidraw also uses the
system font for it.
