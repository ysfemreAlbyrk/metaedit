//! `metaedit docs` — renders a self-contained HTML reference.
//!
//! The field tables are generated from the live schema registry, so the
//! document can never drift from what the binary actually supports. A
//! machine-readable copy of the registry is embedded as JSON for AI agents
//! and tooling.

use metaedit_core::schema;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const NS_COLORS: &[(&str, &str, &str)] = &[
    // (ns, accent, blurb)
    ("file", "#8caad2", "Facts about the file itself — always present, computed at read time."),
    ("image", "#f0a0be", "Pixel-level structure parsed straight from the container headers."),
    ("exif", "#3fd5ba", "EXIF tags inside JPEG, PNG (eXIf chunk), WebP and TIFF files."),
    ("png", "#a994e6", "PNG textual chunks (tEXt/iTXt/zTXt) — free-form keyword text."),
    ("pdf", "#eeb363", "PDF document-information dictionary plus structural facts."),
    ("xmp", "#f0a0be", "Raw XMP packets — currently read-only."),
    ("audio", "#78c8f5", "Audio tags via lofty — ID3v2, Vorbis comments, MP4 ilst, RIFF INFO."),
    ("video", "#eb82a0", "Video container tags — MP4/M4A atoms, MKV/WebM EBML tags, AVI INFO."),
    ("office", "#78a0eb", "Office document properties — OOXML core/app.xml and ODF meta.xml."),
    ("epub", "#c8a06e", "EPUB package-document metadata (OPF dc:* elements)."),
    ("archive", "#d2aa50", "Archive-level metadata — ZIP EOCD comments and container facts."),
    ("pe", "#a0a0af", "PE/COFF executable headers and VERSIONINFO resources — read-only."),
    ("font", "#96bec8", "sfnt name-table records — TTF/OTF/TTC font metadata."),
    ("svg", "#b4d278", "SVG document metadata — title, desc and Dublin Core elements."),
    ("fs", "#8caad2", "Filesystem timestamps — writable for every file type."),
];

fn ns_accent(ns: &str) -> &'static str {
    NS_COLORS
        .iter()
        .find(|(n, _, _)| *n == ns)
        .map(|(_, c, _)| *c)
        .unwrap_or("#7e8c9e")
}

fn kinds_str(spec: &schema::FieldSpec) -> String {
    if spec.kinds.is_empty() {
        "all".into()
    } else {
        spec.kinds
            .iter()
            .map(|k| k.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn registry_json() -> String {
    let arr: Vec<_> = schema::all_fields()
        .iter()
        .map(|s| {
            serde_json::json!({
                "key": s.key,
                "label": s.label,
                "namespace": s.namespace(),
                "writable": s.writable,
                "value_kind": s.value_kind,
                "description": s.description,
                "example": s.example,
                "kinds": s.kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
            })
        })
        .collect();
    serde_json::to_string_pretty(&arr).unwrap_or_else(|_| "[]".into())
}

fn field_tables() -> String {
    let mut out = String::new();
    for (ns, _, blurb) in NS_COLORS {
        let specs: Vec<_> = schema::all_fields()
            .iter()
            .filter(|s| s.namespace() == *ns)
            .collect();
        if specs.is_empty() {
            continue;
        }
        out.push_str(&format!(
            r##"<section class="ns" id="ns-{ns}">
<h2><span class="nsbadge" style="--c:{c}">{ns}</span> <span class="nscount">{n} fields</span></h2>
<p class="blurb">{blurb}</p>
<table>
<thead><tr><th>Key</th><th>Type</th><th>Access</th><th>Applies to</th><th>Description</th><th>Example</th></tr></thead>
<tbody>"##,
            ns = ns,
            c = ns_accent(ns),
            n = specs.len(),
            blurb = esc(blurb),
        ));
        for s in specs {
            let ex = s
                .example
                .map(|e| format!("<code>{}</code>", esc(e)))
                .unwrap_or_else(|| "—".into());
            out.push_str(&format!(
                r##"<tr id="f-{key}">
<td><code class="k">{key}</code><div class="lbl">{label}</div></td>
<td><span class="kind">{vk}</span></td>
<td>{rw}</td>
<td class="dim">{kinds}</td>
<td>{desc}</td>
<td>{ex}</td>
</tr>"##,
                key = esc(s.key),
                label = esc(s.label),
                vk = format!("{:?}", s.value_kind).to_lowercase(),
                rw = if s.writable {
                    r#"<span class="rw ok">read&nbsp;/&nbsp;write</span>"#
                } else {
                    r#"<span class="rw ro">read&#8209;only</span>"#
                },
                kinds = esc(&kinds_str(s)),
                desc = esc(s.description),
                ex = ex,
            ));
        }
        out.push_str("</tbody></table></section>");
    }
    out
}

const COMMANDS: &[(&str, &str, &str, &str)] = &[
    // signature, summary, flags, example
    (
        "metaedit inspect FILE [--filter SUBSTR]",
        "List every metadata field of a file: present values plus writable-but-empty slots.",
        "--json · --filter SUBSTR",
        "metaedit inspect photo.jpg --json",
    ),
    (
        "metaedit get FILE KEY",
        "Print a single field's value. Empty output when the field is absent.",
        "--json",
        "metaedit get photo.jpg exif.make",
    ),
    (
        "metaedit set FILE --set K=V ... [--remove K ...]",
        "Apply edits. In-place first; falls back to a sibling copy on failure.",
        "--set K=V · --remove K · --mode auto|content|patch · --output PATH · --no-copy · --dry-run · --no-history · --json",
        "metaedit set photo.jpg -s exif.artist=\"Jane Doe\" -s fs.modified=\"2020-01-01 10:00:00\"",
    ),
    (
        "metaedit schema [--kind K] [--writable]",
        "List every field key with its type, writability and examples.",
        "--kind jpeg|png|webp|tiff|gif|pdf|mp3|flac|ogg|m4a|wav|mp4|mkv|avi|office|epub|zip|rar|7z|exe|font|svg · --writable · --json",
        "metaedit schema --kind mp3 --writable",
    ),
    (
        "metaedit history FILE [--dir]",
        "Show the recorded mutation history of a file.",
        "--dir · --json",
        "metaedit history photo.jpg",
    ),
    (
        "metaedit undo FILE",
        "Restore the snapshot taken before the most recent mutation.",
        "--json",
        "metaedit undo photo.jpg",
    ),
    (
        "metaedit restore FILE ID",
        "Restore the snapshot captured by a specific history entry.",
        "--json",
        "metaedit restore photo.jpg 3",
    ),
    (
        "metaedit docs [--output PATH] [--stdout]",
        "Write this document (regenerated from the live schema).",
        "--output PATH · --stdout",
        "metaedit docs --output reference.html",
    ),
    (
        "metaedit structure FILE",
        "Dump the raw container layout (PNG chunks, JPEG markers, RIFF chunks, GIF blocks, TIFF IFDs, PDF objects, MP3/FLAC/OGG frames, MP4 atoms, EBML elements, ZIP records, PE sections, sfnt tables, SVG nodes) plus anomalies: bad CRCs, unknown chunk types, bytes hidden after the logical end of the file.",
        "--json",
        "metaedit structure photo.png",
    ),
];

const ERROR_CODES: &[(&str, &str)] = &[
    ("FILE_NOT_FOUND", "The path does not exist."),
    ("FILE_NOT_READABLE", "The file could not be read."),
    ("FILE_NOT_WRITABLE", "Writing failed; permission denied or locked file."),
    ("UNSUPPORTED_FILE_TYPE", "No provider knows how to edit this container."),
    ("CORRUPT_FILE", "Signature matched but the structure is invalid/truncated."),
    ("UNKNOWN_FIELD", "The field key is not in the schema — check `metaedit schema`."),
    ("FIELD_NOT_WRITABLE", "The field is read-only or does not apply to this file type."),
    ("INVALID_VALUE", "The value failed to parse for the field's value kind."),
    ("WRITE_FAILED", "Serialization or disk write failed."),
    ("PROVIDER_FAILED", "A format-specific writer failed."),
    ("HISTORY_EMPTY", "No restorable history entries exist for this file."),
    ("HISTORY_CORRUPT", "The history log contains an unreadable line."),
    ("RESTORE_TARGET_MISSING", "The referenced snapshot file is missing."),
    ("INTERNAL", "Something unexpected went wrong — please report it."),
];

fn commands_html() -> String {
    let mut out = String::new();
    for (sig, summary, flags, ex) in COMMANDS {
        out.push_str(&format!(
            r##"<div class="cmd">
<h3><code>{sig}</code></h3>
<p>{summary}</p>
<p class="flags">{flags}</p>
<pre><button class="copy" title="copy">copy</button>{ex}</pre>
</div>"##,
            sig = esc(sig),
            summary = esc(summary),
            flags = esc(flags),
            ex = esc(ex),
        ));
    }
    out
}

fn errors_html() -> String {
    let mut rows = String::new();
    for (code, desc) in ERROR_CODES {
        rows.push_str(&format!(
            "<tr><td><code class=\"k\">{code}</code></td><td>{desc}</td></tr>",
            code = code,
            desc = esc(desc)
        ));
    }
    format!("<table><tbody>{rows}</tbody></table>")
}

pub fn render(version: &str) -> String {
    let fields = field_tables();
    let commands = commands_html();
    let errors = errors_html();
    let registry = registry_json();
    let generated = chrono::Local::now().format("%Y-%m-%d %H:%M").to_string();
    let field_count = schema::all_fields().len();

    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>metaedit — field &amp; command reference</title>
<style>
:root {{
  --bg:#0b0e14; --panel:#10151e; --raised:#161c28; --edge:#263040;
  --text:#dfe6ef; --dim:#7e8c9e; --accent:#3fd5ba; --amber:#eeb363;
  --violet:#a994e6; --danger:#f06670;
}}
* {{ box-sizing:border-box; margin:0; padding:0 }}
html {{ scroll-behavior:smooth }}
body {{
  background:var(--bg); color:var(--text);
  font:15px/1.6 -apple-system,"Segoe UI",Inter,Roboto,sans-serif;
}}
code,kbd,pre {{ font-family:"Cascadia Code","JetBrains Mono",Consolas,monospace }}
a {{ color:var(--accent); text-decoration:none }}
a:hover {{ text-decoration:underline }}
.wrap {{ max-width:1060px; margin:0 auto; padding:0 28px }}
nav {{
  position:sticky; top:0; z-index:10; background:rgba(11,14,20,.88);
  backdrop-filter:blur(10px); border-bottom:1px solid var(--edge);
}}
nav .wrap {{ display:flex; align-items:center; gap:26px; height:56px }}
nav .logo {{ font-weight:700; font-size:17px }}
nav .logo i {{ color:var(--accent); font-style:normal }}
nav .links {{ display:flex; gap:18px; margin-left:auto }}
nav .links a {{ color:var(--dim); font-size:13px }}
nav .links a:hover {{ color:var(--text); text-decoration:none }}
.hero {{ padding:72px 0 44px }}
.hero h1 {{ font-size:56px; letter-spacing:-1.5px }}
.hero h1 i {{ color:var(--accent); font-style:normal }}
.hero p {{ color:var(--dim); font-size:17px; max-width:560px; margin-top:12px }}
.hero .meta {{ margin-top:22px; display:flex; gap:10px; flex-wrap:wrap }}
.pill {{
  border:1px solid var(--edge); background:var(--panel); color:var(--dim);
  border-radius:999px; padding:4px 14px; font-size:12.5px;
}}
section.block {{ margin:56px 0 }}
section.block > h2 {{ font-size:26px; margin-bottom:6px }}
section.block > p.blurb, p.blurb {{ color:var(--dim); margin-bottom:18px }}
.grid {{ display:grid; grid-template-columns:repeat(auto-fill,minmax(320px,1fr)); gap:14px }}
.cmd {{
  background:var(--panel); border:1px solid var(--edge); border-radius:10px;
  padding:18px 20px;
}}
.cmd h3 code {{ font-size:13.5px; color:var(--accent) }}
.cmd p {{ margin-top:8px; font-size:14px }}
.cmd .flags {{ color:var(--dim); font-size:12.5px }}
pre {{
  position:relative; margin-top:12px; background:#0e1320;
  border:1px solid var(--edge); border-radius:8px; padding:12px 14px;
  font-size:13px; overflow-x:auto; white-space:pre-wrap; color:#c8e8e0;
}}
pre .copy {{
  position:absolute; top:6px; right:8px; font-size:11px; cursor:pointer;
  background:var(--raised); color:var(--dim); border:1px solid var(--edge);
  border-radius:6px; padding:2px 8px;
}}
pre .copy:hover {{ color:var(--text) }}
section.ns {{ margin:44px 0 }}
section.ns h2 {{ display:flex; align-items:center; gap:12px; font-size:22px }}
.nsbadge {{
  font-family:"Cascadia Code",Consolas,monospace; font-size:13px;
  color:var(--c,#8caad2); border:1px solid; border-radius:6px; padding:3px 10px;
  background:color-mix(in srgb, var(--c,#8caad2) 12%, transparent);
}}
.nscount {{ font-size:12px; color:var(--dim); font-weight:400 }}
table {{
  width:100%; border-collapse:collapse; background:var(--panel);
  border:1px solid var(--edge); border-radius:10px; overflow:hidden; font-size:13.5px;
}}
thead th {{
  text-align:left; padding:10px 14px; font-size:11px; letter-spacing:.08em;
  text-transform:uppercase; color:var(--dim); border-bottom:1px solid var(--edge);
  background:var(--raised);
}}
tbody td {{ padding:10px 14px; border-bottom:1px solid #1a2230; vertical-align:top }}
tbody tr:last-child td {{ border-bottom:none }}
tbody tr:hover {{ background:#131a26 }}
code.k {{ color:var(--accent); font-size:12.5px }}
.lbl {{ color:var(--dim); font-size:11.5px; margin-top:2px }}
.kind {{ color:var(--violet); font-size:12px }}
.rw.ok {{ color:var(--accent); font-size:11.5px }}
.rw.ro {{ color:var(--dim); font-size:11.5px }}
.dim {{ color:var(--dim) }}
.cards2 {{ display:grid; grid-template-columns:1fr 1fr; gap:14px }}
@media (max-width:760px) {{ .cards2 {{ grid-template-columns:1fr }} .hero h1 {{ font-size:40px }} }}
.card {{
  background:var(--panel); border:1px solid var(--edge); border-radius:10px; padding:18px 20px;
}}
.card h3 {{ font-size:15px; margin-bottom:8px }}
.card p, .card li {{ color:var(--dim); font-size:13.5px }}
.card ul {{ padding-left:18px }}
.card li {{ margin:4px 0 }}
.flow {{
  display:flex; align-items:center; gap:0; flex-wrap:wrap; margin:14px 0;
}}
.flow .step {{
  background:var(--raised); border:1px solid var(--edge); border-radius:8px;
  padding:10px 16px; font-size:13px;
}}
.flow .arr {{ color:var(--dim); padding:0 10px; font-size:16px }}
.flow .step.alt {{ border-color:var(--amber); color:var(--amber) }}
.exit td:first-child {{ font-family:monospace; color:var(--amber); width:70px }}
footer {{
  border-top:1px solid var(--edge); margin-top:64px; padding:26px 0 40px;
  color:var(--dim); font-size:12.5px;
}}
</style>
</head>
<body>
<nav><div class="wrap">
  <div class="logo">meta<i>edit</i></div>
  <div class="links">
    <a href="#commands">Commands</a>
    <a href="#fields">Fields</a>
    <a href="#values">Values</a>
    <a href="#editing">Editing &amp; history</a>
    <a href="#ai">For AI</a>
  </div>
</div></nav>

<div class="wrap">
<header class="hero">
  <h1>meta<i>edit</i></h1>
  <p>Read and write file metadata — EXIF, PNG text, PDF info, audio &amp; video
     tags, Office/EPUB properties, archive comments, PE &amp; font internals,
     SVG and filesystem timestamps — with a git-like undo history and an
     AI-friendly CLI.</p>
  <p style="margin-top:10px;font-size:13.5px">Supported containers:
     JPEG · PNG · WebP · TIFF · GIF · PDF · MP3 · FLAC · OGG/Opus · M4A · WAV ·
     MP4 · MKV/WebM · AVI · DOCX/XLSX/PPTX · ODT/ODS/ODP · EPUB · ZIP · RAR · 7z ·
     EXE/DLL · TTF/OTF/TTC · SVG</p>
  <div class="meta">
    <span class="pill">v{version}</span>
    <span class="pill">{field_count} registered fields</span>
    <span class="pill">generated {generated}</span>
  </div>
</header>

<section class="block" id="commands">
  <h2>Commands</h2>
  <p class="blurb">Every command accepts <code>--json</code> for machine-readable output.</p>
  <div class="grid">{commands}</div>
</section>

<section class="block" id="fields">
  <h2>Field reference</h2>
  <p class="blurb">Dotted keys are stable identifiers. Anything marked
  <span class="rw ro">read&#8209;only</span> is computed and cannot be set;
  everything else round-trips through <code>metaedit set</code>.</p>
  {fields}
</section>

<section class="block" id="values">
  <h2>Value kinds</h2>
  <div class="cards2">
    <div class="card"><h3>text / text_list</h3>
      <p>Free-form strings. Lists are joined with <code>, </code>.</p></div>
    <div class="card"><h3>datetime</h3>
      <p>Accepts <code>YYYY-MM-DD HH:MM:SS</code>, ISO-8601,
      <code>YYYY:MM:DD HH:MM:SS</code> (EXIF) or <code>D:YYYYMMDDHHmmSS</code> (PDF).
      Stored/displayed as <code>YYYY-MM-DD HH:MM:SS</code> local time.</p></div>
    <div class="card"><h3>integer / decimal / rational</h3>
      <p>Rationals accept <code>1/125</code> or decimals like <code>5.6</code>.</p></div>
    <div class="card"><h3>gps_coord / gps_altitude</h3>
      <p>Decimal degrees (<code>41.0082</code>, negative = south/west) and meters
      above sea level (negative = below). Ref tags are written automatically.</p></div>
    <div class="card"><h3>boolean / raw</h3>
      <p><code>true</code>/<code>false</code>; raw fields are opaque blobs, never editable.</p></div>
  </div>
</section>

<section class="block" id="editing">
  <h2>Editing model</h2>
  <p class="blurb">In-place editing is always preferred. When the original file
  can't be written, a sibling copy is produced instead of failing — pass
  <code>--no-copy</code> to disable the fallback, or <code>--output</code> to
  write a copy explicitly.</p>
  <div class="flow">
    <div class="step">metaedit set file …</div><div class="arr">→</div>
    <div class="step">snapshot for history</div><div class="arr">→</div>
    <div class="step">write in place</div><div class="arr">→</div>
    <div class="step alt">failed? write name.copy1.ext</div>
  </div>
  <div class="cards2">
    <div class="card"><h3>Two edit modes</h3>
      <p><code>--mode content</code> makes the file <em>become</em> the value —
      images re-encode to the new dimensions, formats transcode. <code>--mode
      patch</code> rewrites only the <em>stored declaration</em> in the header
      (IHDR dims, mvhd duration, app.xml stats…) and leaves content bytes
      untouched, so the file reports a value it may not physically hold.
      <code>--mode auto</code> (default) picks per field: transform where one
      exists, patch where only a declaration exists. <code>file.size</code>
      can't be patched — the OS reports the real byte count.</p></div>
    <div class="card"><h3>History</h3>
      <p>Before every mutation the file is snapshotted into
      <code>%LOCALAPPDATA%/metaedit/history/</code> and an entry is appended to a
      JSONL log. <code>undo</code> and <code>restore FILE ID</code> roll back —
      and are themselves recorded, so undoing an undo works.</p></div>
    <div class="card"><h3>Safety</h3>
      <ul>
        <li>Atomic writes: temp file + rename, never a half-written file.</li>
        <li>TIFF strips, tiles and thumbnails survive rewrites.</li>
        <li>Per-field outcomes — one bad edit never sinks the rest.</li>
      </ul></div>
  </div>
</section>

<section class="block" id="ai">
  <h2>For AI agents &amp; scripts</h2>
  <div class="cards2">
    <div class="card"><h3>Discovery flow</h3>
      <pre><button class="copy">copy</button>metaedit schema --kind jpeg --json
metaedit inspect file --json
metaedit set file --set k=v --dry-run --json</pre>
      <p>Check <code>writable</code> and <code>value_kind</code> before setting.</p></div>
    <div class="card"><h3>Errors</h3>
      <pre><button class="copy">copy</button>{{"error": {{
  "code": "UNKNOWN_FIELD",
  "message": "unknown field \"exif.mak\"",
  "hint": "did you mean \"exif.make\"?"
}}}}</pre>
      <p>Errors always go to stderr; <code>hint</code> tells you what to do next.</p></div>
  </div>
  <table class="exit"><tbody>
    <tr><td>0</td><td>success</td></tr>
    <tr><td>1</td><td>hard error — see error.code</td></tr>
    <tr><td>4</td><td>partial failure — inspect <code>outcomes[]</code></td></tr>
  </tbody></table>
  <h3 style="margin:26px 0 10px">Error codes</h3>
  {errors}
</section>

<section class="block">
  <h2>Machine-readable registry</h2>
  <p class="blurb">The exact field registry this build supports — also available
  live via <code>metaedit schema --json</code>.</p>
  <script type="application/json" id="field-registry">{registry}</script>
  <pre><button class="copy">copy</button>document.getElementById('field-registry').textContent</pre>
</section>
</div>

<footer><div class="wrap">
  generated by <code>metaedit docs</code> — field &amp; command reference · MIT
</div></footer>

<script>
document.querySelectorAll('pre .copy').forEach(function(b){{
  b.addEventListener('click',function(){{
    var t=b.parentNode.textContent.replace(/^copy/,'');
    navigator.clipboard&&navigator.clipboard.writeText(t);
    b.textContent='copied'; setTimeout(function(){{b.textContent='copy'}},1200);
  }});
}});
</script>
</body>
</html>"##,
        version = esc(version),
        field_count = field_count,
        generated = generated,
        commands = commands,
        fields = fields,
        errors = errors,
        registry = registry,
    )
}
