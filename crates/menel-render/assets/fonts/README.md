# Bundled fonts

Embedded in `menel-render` so MENEL looks the same on every machine (ADR-0009). All three
families are under the SIL Open Font License 1.1; their licences sit next to the files.

| File | Family, release | Source |
| --- | --- | --- |
| `Inter-Regular.ttf`, `Inter-Medium.ttf`, `Inter-SemiBold.ttf` | Inter 4.1 | <https://github.com/rsms/inter/releases/tag/v4.1> (`extras/ttf/`) |
| `JetBrainsMono-Regular.ttf`, `-Bold`, `-Italic`, `-BoldItalic` | JetBrains Mono 2.304 | <https://github.com/JetBrains/JetBrainsMono/releases/tag/v2.304> (`fonts/ttf/`) |
| `SpaceGrotesk-Bold.ttf` | Space Grotesk 2.0.0 | <https://github.com/floriankarsten/space-grotesk/releases/tag/2.0.0> (`fonts/ttf/static/`) |

SHA-256 of the release archives they were taken from:

```
9883fdd4a49d4fb66bd8177ba6625ef9a64aa45899767dde3d36aa425756b11e  Inter-4.1.zip
6f6376c6ed2960ea8a963cd7387ec9d76e3f629125bc33d1fdcd7eb7012f7bbf  JetBrainsMono-2.304.zip
229acc18a1e3cfd0d03b634583e381c6e5ba8073f49b0bf923565a6b089b75aa  space-grotesk-2.0.0.zip
```

Space Grotesk has no static SemiBold, so the wordmark uses Bold. To update a family, replace the
files from its official release, update this table, and check the UI gallery.
