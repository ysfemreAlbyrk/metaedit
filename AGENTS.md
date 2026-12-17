# metaedit

Universal metadata editor: EXIF (JPEG/PNG/WebP/TIFF), PNG text chunks, PDF
info, audio tags (MP3/FLAC/OGG/M4A/WAV via lofty), video (MP4/MKV/AVI),
Office (OOXML + ODF), EPUB, archives (ZIP/RAR/7z), PE executables, fonts
(TTF/OTF/TTC), SVG, filesystem timestamps, plus computed file/image facts.
Two frontends share `metaedit-core`.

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
- Raw layout: `metaedit structure FILE` → `structure::analyze()` dispatches
  to `struct_*.rs` walkers: PNG chunks (CRC check, ancillary/private/
  safe-to-copy flags), JPEG markers, RIFF/GIF/TIFF/PDF blocks, MP3/FLAC/OGG
  frames, MP4 atoms, EBML elements, ZIP records, PE sections, sfnt tables,
  SVG nodes; reports `trailing_bytes` and anomalies in `warnings`.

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
- egui traps hit for real: `ui.horizontal` children get a `max_rect`
  truncated ~13px short of the panel height (bar content then centers too
  high — give bar rows a scoped Ui with the true rect); `ui.vertical_centered`
  grabs ALL remaining width (compare's arrows column pushed the right pane
  offscreen — use `allocate_ui_with_layout` for fixed-width centered cells);
  `Frame::show` inside `right_to_left` collapses to zero size (paint pills
  manually).
- `metaedit-gui <file>… [--mode compare|structure]` preloads files/mode —
  used for doc screenshots. `_shot.ps1` must run DPI-aware or it crops the
  right third of the window (SetProcessDPIAware is in the script — keep it).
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
- Field keys are namespaced: `exif.*`, `png.*`, `pdf.*`, `audio.*`,
  `video.*`, `office.*`, `epub.*`, `font.*`, `svg.*`, `fs.*`, `xmp.*`,
  `file.*`, `image.*` (all writable — see below); `archive.*` (zip
  comment writable, facts computed), `pe.*` (read-only — VERSIONINFO
  writes would need an .rsrc rebuild). The canonical list lives in
  `metaedit-core/src/schema.rs::FIELDS` — extend it there, then wire
  providers in `providers/mod.rs` + `struct_*.rs` in `structure.rs`.
- `file.*` ops run AFTER the byte write in `apply_edits` on
  `output_path` — they can rename/move it, so the engine returns
  `output_path` and the GUI reopens at `report.output_path` (both save
  and compare-save paths handle this). Name/ext values are sanitized
  (`valid_name_piece` rejects separators and reserved chars).
  `file.mime_type`/`file.type` are NOT sysops — `apply_embedded` stage 0
  routes them to `fileinfo::apply_format_edits` (image transcode), which
  returns `Option<FileKind>`; the engine then auto-queues a
  `file.extension` rename to `canonical_extension`. `file.permissions`
  accepts "+hidden"/"-flag" toggles and "Read & Write, hidden" strings
  (Windows attrs via SetFileAttributesW) or octal modes on Unix.
- Apply order inside `apply_embedded` for image kinds: `image.*`
  transforms via `fileinfo::transform_image` (resize + color + bit-depth
  + interlace + compression, one decode→re-encode pass — drops embedded
  data) → `xmp.packet` (JPEG APP1 / WebP XMP chunk via
  `providers/xmp.rs`; PNG goes through the iTXt text path, keyword
  `XML:com.adobe.xmp`) → exif/png_text providers. PDF's packet is the
  catalog `/Metadata` stream, handled in `pdf::apply_xmp`. JPEG encode
  uses `jpeg-encoder` (quality + progressive), GIF uses `gif::Encoder`
  (interlaced flag), PNG uses `PngEncoder` FilterType::Adaptive.
- `EditOptions.mode` (`EditMode::Auto|Content|Patch`, CLI `--mode`, GUI
  segmented pill) chooses between the real transform and poking only the
  stored declaration. Patch routes: image fields →
  `fileinfo::patch_image_header` (PNG IHDR + CRC recompute, JPEG SOF,
  GIF LSD, TIFF IFD; megapixels derives w/h from declared aspect);
  video/audio timing+dims → `video::patch_{mp4,avi,mkv}_timing` /
  `patch_m4a_duration` (mvhd/mdhd/tkhd, avih/strh/strf, EBML
  Duration/PixelWidth/DefaultDuration); `font.units_per_em` → head poke.
  `file.size`/`file.size_bytes` are intercepted in `apply_edits` BEFORE
  provider dispatch in patch mode → Failed outcome (size isn't stored in
  the file). MP4 `video.fps` fails in patch mode (stts re-times
  playback, not a label); AVI `video.fps` pokes avih µs/frame +
  strh dwRate; patch outcomes carry "…patched — content untouched" notes.
- `pdf.version` is a post-save header patch (`patch_header_version`) —
  lopdf `save_modern` force-bumps the declared version to ≥1.5 because
  it emits object streams. `office.application`/`company` for OOXML live
  in `docProps/app.xml` (a second package part, patched after core.xml;
  `register_app_part` adds Content_Types/rels when absent); for ODF,
  `office.application` maps to `meta:generator` and `office.company`
  fails cleanly. `font.*` strings rebuild the whole sfnt: `name` table
  is regenerated (all records for an ID are rewritten, incl. Mac
  platform-1), directory checksums recomputed and
  `head.checkSumAdjustment` fixed to 0xB1B0AFBA. TTC collections are
  read-only (shared tables). `svg.width/height/viewbox` are surgical
  attribute patches on the root open tag (`find_attr` scans the tag
  text; insertion lands before `>`/`/>`).
- GUI edit widgets branch on `f.value_kind`: Boolean → checkbox,
  Raw → multiline TextEdit (xmp.packet is big XML), else singleline.
- Detection is magic-first: `detect.rs` sniffs ZIP members (mimetype→epub/
  odf, docProps→office), ISOBMFF brands, EBML DocType, RIFF forms, PE
  headers, sfnt versions; `is_zip_based()` groups Office/EPUB/ZIP.
- `file.*` = name/dir/size/type/extension/mime/permissions/readonly for
  every file; `image.*` = width/height/megapixels/bit_depth/color_type/
  interlace/compression for JPEG/PNG/WebP/TIFF/GIF — parsed from raw
  headers in `providers/fileinfo.rs`, never from EXIF. `fact()` reads
  `writable` from the spec, so schema flips propagate automatically.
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
- GUI is borderless (`with_decorations(false)`): `title_bar()` draws the
  40px app bar (mark + wordmark, drag zone via `ViewportCommand::StartDrag`,
  double-click maximize, centered `nav_switch` mode pill, min/max/close),
  `resize_zones()` adds 8 edge `Area`s with `ViewportCommand::BeginResize` —
  both skipped when maximized. Under it, `views/topbar.rs` is the 42px doc
  bar: tab chips + "+" left (measured-rect `new_child` region), the active
  view's control cluster right (`edit_controls` in Edit mode). Window
  icon/VERSIONINFO come from `metaedit-gui/build.rs` (windres →
  `assets/icon.ico`).
- New deps for extended formats: `lofty` (audio, Probe guesses by
  content), `mp4ameta` (MP4 ilst, needs mdat atom), `pelite` (PE
  VERSIONINFO, read-only by design), `zip` (deflate only), `quick-xml`.
  Provider quirks: `ItemKey::UnsyncLyrics` for ID3v2 lyrics; `TagType`/
  `FileType`/`ItemKey` are `#[non_exhaustive]`; `pelite` VersionInfo needs
  a `Vec<u64>`-aligned buffer; OOXML keeps `mimetype` stored-uncompressed.
