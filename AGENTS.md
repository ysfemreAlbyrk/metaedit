# metaedit

Metadata editor for files: EXIF (JPEG/PNG/WebP/TIFF), PNG text chunks,
PDF info dictionary, filesystem timestamps, plus computed file/image
facts. Two frontends share `metaedit-core`.

## Layout
- `crates/metaedit-core` — engine: detection, schema registry, providers, history
- `crates/metaedit-cli`  — `metaedit` binary (AI/agent-friendly, `--json`)
- `crates/metaedit-gui`  — `metaedit-gui` binary (egui desktop app)

## Commands
- Build all:      `cargo build --workspace`
- Release:        `cargo build --release --workspace`
- Test:           `cargo test -p metaedit-core` (generates fixtures itself)
- CLI help:       `target/debug/metaedit --help`
- HTML reference: `metaedit docs [--output PATH] [--stdout]`
  (self-contained, regenerated from the live schema; the registry is also
  embedded as a `<script type="application/json">` block for tooling).
  New CLI commands must also be added to `docs.rs::COMMANDS`.
- Raw layout: `metaedit structure FILE` → `structure::analyze()` walks PNG
  chunks (CRC check, ancillary/private/safe-to-copy flags), JPEG markers,
  RIFF/GIF/TIFF/PDF blocks; reports `trailing_bytes` after the logical end
  and anomalies in `warnings`.

## GUI modes & tabs
- Per-file state lives in `Document` (path/insp/edits/removed/original/
  history/thumb/structure); `App.docs: Vec<Document>` + `App.active` drives
  the tab strip in `top_bar`. `open_doc` dedupes by path; `try_close_tab`
  arms `armed_close` on dirty tabs (second click discards). Ctrl+W closes,
  Ctrl+Tab/Shift+Ctrl+Tab cycle, middle-click closes.
- `Mode` enum: `Edit` (active tab), `Compare` (two `CompareSide`s),
  `Structure` (active tab's `doc.structure`). Focusing a tab while in
  Compare switches back to Edit.
- Compare renders a SINGLE ScrollArea of unified rows (`cmp_rows`): each
  row = left label | left value | arrows | right value | right label over
  the ordered union of both files' keys, so the halves can never desync;
  a field missing on one side shows "not present". `→`/`←` push the shown
  value into the other side's `edits` (enabled only when that side's field
  is writable). Drop position picks the side via pointer x vs
  `content_rect().center().x`.
- Left sidebar is hidden in Compare; Ctrl+O/S/Z only act in Edit mode.
- Borrow pattern: `cmp_rows` takes `&mut Option<CompareSide>` for both
  halves (disjoint fields, so both can be borrowed); UI intents return as
  `CmpAction`s applied to `App` after rendering.
- Icons come from the `egui-phosphor` crate (Phosphor regular font,
  MIT/Apache) — `ic::` alias (`use egui_phosphor::regular as ic;`), keep it
  pinned at `0.11` for egui 0.33. `install_symbol_font` additionally appends
  a system font (Segoe UI Symbol on Windows, Noto/DejaVu on Linux,
  Symbols/SFNS on macOS) LAST in each family as a fallback for plain text
  symbols like ●.
- Dirty checks must use `differs(edit, orig)` — it treats "" and None as
  equal; naive `Some(v) != orig` makes untouched empty fields look modified
  (the entry-inserting TextEdit writes "" for absent values).

## Conventions
- Field keys are namespaced: `exif.*`, `png.*`, `pdf.*`, `xmp.*`, `fs.*`
  (writable), `file.*`, `image.*` (computed, read-only).
  The canonical list lives in `metaedit-core/src/schema.rs::FIELDS` —
  extend it there, then wire providers.
- `file.*` = name/dir/size/type/extension/mime/permissions/readonly for
  every file; `image.*` = width/height/megapixels/bit_depth/color_type/
  interlace/compression for JPEG/PNG/WebP/TIFF/GIF — parsed from raw
  headers in `providers/fileinfo.rs`, never from EXIF.
- Providers' "absent fill" loops must only fill keys they own
  (`exif.*`/`png.*`, `pdf.*`); `engine::inspect` dedups by key before
  sorting, keeping the first (valued) occurrence.
- Edits default to in-place; a sibling `.copyN.ext` is produced when
  in-place fails and `--no-copy` isn't set. Per-field outcomes are reported.
- History lives in `<data_dir>/metaedit/history/<path-hash>/`
  (`log.jsonl` + `backups/`). Every mutation snapshots the file first.
- GUI recent files persist to `<data_dir>/metaedit/recent.json`.
- Error codes are stable API (ErrorCode enum) — add, never rename.
- GUI release builds use `windows_subsystem = "windows"` (no console);
  debug keeps the console for logs.
