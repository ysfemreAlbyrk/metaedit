<p align="center">
  <img src="assets/banner.png" alt="metaedit — universal metadata editor" width="100%">
</p>

<p align="center">
  <strong>Read & edit the metadata of almost any file — images, audio, video, Office,<br>
  EPUB, archives, executables, fonts, SVG — with a git-style history of every change.</strong>
</p>

<p align="center">
  <a href="#installation">Install</a> ·
  <a href="#cli">CLI</a> ·
  <a href="#gui">GUI</a> ·
  <a href="#fields">Fields</a> ·
  <a href="#for-ai-agents">AI agents</a>
</p>

---

## What it does

`metaedit` is a small Rust workspace with three parts:

| crate | binary | purpose |
|---|---|---|
| `metaedit-core` | — | detection, field registry, read/write providers, history engine |
| `metaedit-cli` | `metaedit` | scriptable / AI-friendly command line (`--json` everywhere) |
| `metaedit-gui` | `metaedit-gui` | desktop app (egui) — tabs, compare, structure inspection |

<p align="center">
  <img src="assets/screenshot.png" alt="metaedit GUI" width="90%">
</p>

## Installation

```sh
cargo install --path crates/metaedit-cli   # → `metaedit`
cargo install --path crates/metaedit-gui   # → `metaedit-gui`
```

Or grab `metaedit.exe` / `metaedit-gui.exe` from the latest
[release](https://github.com/ysfemreAlbyrk/metaedit/releases).

## CLI

Designed for both humans and AI agents — every command accepts `--json`,
errors carry stable codes + hints, and `metaedit docs` emits a full
self-contained HTML reference.

```sh
metaedit inspect photo.jpg               # list all fields
metaedit get photo.jpg exif.artist       # one value
metaedit set photo.jpg --set exif.artist="Jane" --set fs.modified="2020-01-01 12:00:00"
metaedit set photo.jpg -s image.width=2048 --mode patch   # rewrite the declaration only
metaedit schema --kind jpeg              # what can I edit on this kind?
metaedit docs                            # write metaedit-docs.html
metaedit history photo.jpg               # every change ever made
metaedit undo photo.jpg                  # revert the last change
metaedit restore photo.jpg <id>          # revert to any snapshot
metaedit structure photo.png             # raw container layout
```

**Two edit modes.** `--mode content` makes the file *become* the value —
images re-encode to real dims, formats transcode. `--mode patch` rewrites only
the *stored declaration* in the header (IHDR dims, mvhd duration, app.xml
stats…) and leaves content bytes untouched, so the file reports a value it
doesn't physically hold. `--mode auto` (default) picks per field. One honest
exception: `file.size` can't be patched — the OS reports the real byte count.

<p align="center">
  <img src="assets/modes.png" alt="content mode transforms the bytes; patch mode rewrites only the declared value" width="80%">
</p>

**Editing model.** metaedit edits *in place* whenever it can. When a write
fails (locked file, unsupported layout) it falls back to writing
`file.copy1.ext` and tells you which strategy was used. Before every mutation
a byte-level snapshot is stored under
`%LOCALAPPDATA%/metaedit/history/<sha>/` — so `undo` and `restore` always work,
and undoing is itself a recorded, undoable change.

```jsonc
// metaedit inspect photo.jpg --json
{
  "path": "photo.jpg",
  "kind": "jpeg",
  "fields": [
    { "key": "exif.make", "label": "Make", "value": "Canon", "writable": true, "source": "exif" },
    { "key": "file.mime_type", "label": "MIME Type", "value": "image/jpeg", "writable": false }
  ]
}
```

## GUI

`metaedit-gui` — or drop a file onto the window. The chrome is two thin
bands: an **app bar** (wordmark · centered `Edit | Compare | Structure`
switcher · window controls) and a **doc bar** (file tabs on the left, the
active view's controls on the right).

- **Edit** — tabbed multi-file editing. Fields grouped by namespace
  (exif / png / pdf / audio / video / office / epub / archive / pe / font /
  svg / file / image / xmp / fs), per-field copy & "now" buttons, modified
  indicators, collapsible groups, filter, JSON copy/export, image preview
  window, history sidebar with restore. The `auto | content | patch only`
  segmented control in the doc bar selects how edits are realized (see
  *Two edit modes* above).
- **Compare** — load two files side by side. Unified aligned rows show the
  ordered union of both files' fields; `→`/`←` buttons push a value into the
  other side's pending edits when that field is writable there. `≠` marks
  differing values; `⇄` swaps sides.
- **Structure** — the container's physical layout: PNG chunks with CRC
  validation and ancillary/private flags, JPEG markers with APPn/EXIF/XMP/ICC
  previews, MP3/FLAC/OGG frames, MP4 atoms, EBML elements, ZIP records, PE
  sections, sfnt tables, SVG nodes — including trailing bytes after the
  logical end (where hidden data lives).

<table>
  <tr>
    <td><img src="assets/shot-compare.png" alt="Compare mode"></td>
    <td><img src="assets/shot-structure.png" alt="Structure mode"></td>
  </tr>
  <tr>
    <td align="center"><sub>Compare — aligned union rows, push either way</sub></td>
    <td align="center"><sub>Structure — every byte range, annotated</sub></td>
  </tr>
</table>

`metaedit-gui <file>…` opens files into tabs; `--mode compare|structure`
starts straight in that mode (the first two files preload the compare panes).

Shortcuts: `Ctrl+O` open · `Ctrl+S` save · `Ctrl+Z` undo · `Ctrl+W` close tab ·
`Ctrl(+Shift)+Tab` cycle tabs. Middle-click a tab to close it.

## Fields

~160 registered fields across 15 namespaces:

| namespace | writable | examples |
|---|---|---|
| `exif.*` | ✅ | artist, copyright, datetime_original, make, model, gps_latitude… (JPEG, PNG eXIf, WebP, TIFF) |
| `png.*` | ✅ | title, author, description, comment… (tEXt/iTXt chunks) |
| `pdf.*` | ✅ | title, author, subject, keywords, creator, producer, dates |
| `audio.*` | ✅ | title, artist, album, genre, track, bpm, lyrics… (MP3, FLAC, OGG/Opus, M4A, WAV via lofty) |
| `video.*` | ✅ | title, artist, album, genre, description, encoder… (MP4/M4A atoms, AVI INFO; MKV/WebM read-only) |
| `office.*` | ✅ | title, author, company, last_modified_by, revision… (DOCX/XLSX/PPTX, ODT/ODS/ODP) |
| `epub.*` | ✅ | title, author, publisher, language, description, subject… (OPF dc:\*) |
| `archive.*` | mixed | zip comment ✅; RAR/7z facts read-only (member counts, solid, encryption) |
| `font.*` | mixed | family, subfamily, copyright, designer, version… rewritten in the sfnt `name` table with checksum fixups; units_per_em/format are structural |
| `svg.*` | ✅ | title, description, dc:creator, **width/height/viewBox** on the root element |
| `fs.*` | ✅ | modified, accessed, created (SetFileTime on Windows) |
| `file.*` | ✅ | name/directory/extension **rename & move** the file; readonly/permissions toggle OS attributes; size_bytes/size truncate/zero-extend; **type/mime_type transcode** the image (PNG↔JPEG↔WebP↔TIFF↔GIF, auto-renames the extension) |
| `image.*` | ✅ | width/height/megapixels **resize and re-encode** (aspect kept); color_type converts RGBA↔RGB↔grayscale; bit_depth 8↔16 (PNG/TIFF); compression sets PNG level / JPEG quality; interlace toggles JPEG progressive / GIF interlaced |
| `pe.*` | read-only | machine, subsystem, image_type, VERSIONINFO strings… (EXE/DLL) |
| `xmp.*` | ✅ | raw XMP packet — JPEG APP1, WebP `XMP ` chunk, PNG `XML:com.adobe.xmp` iTXt, PDF catalog Metadata stream |

`pdf.version` rewrites the `%PDF-x.y` header; `office.application`/`company`
write `docProps/app.xml` / `meta:generator`. Genuinely computed fields
(audio/video stream facts, archive geometry, PE headers, pdf.page_count,
pdf.encrypted) are shown and exported but not editable.

## For AI agents

```sh
metaedit --help           # documented exit codes: 0 ok, 1 error, 4 partial
metaedit schema           # machine-readable field registry
metaedit inspect f --json # stable JSON on every command
```

Errors are structured — `{ "code": "UNKNOWN_FIELD", "hint": "did you mean
exif.make?" }`. `metaedit docs` produces a single-file HTML reference
(field tables + the full JSON registry embedded for parsers).

## Layout

```
crates/metaedit-core   engine: detect → providers → engine → history
crates/metaedit-cli    metaedit binary
crates/metaedit-gui    metaedit-gui binary (eframe/egui, Phosphor icons)
                       src: main · theme · state · document · chrome · widgets
                       views/: shell, topbar, sidebar, edit, compare,
                       structure, statusbar, drop, shortcuts, preview
assets/                generated art — cargo run -p metaedit-gui --example gen_assets
```

## License

MIT — see [LICENSE](LICENSE).
