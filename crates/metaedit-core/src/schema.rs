use crate::detect::FileKind;
use crate::model::ValueKind;

/// Declarative description of one editable/readable field.
/// Providers map `key` to their internal representation.
pub struct FieldSpec {
    /// Stable public key, e.g. "exif.datetime_original".
    pub key: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub value_kind: ValueKind,
    pub writable: bool,
    pub example: Option<&'static str>,
    /// File kinds this field applies to. Empty = applies to all kinds.
    pub kinds: &'static [FileKind],
    /// EXIF IFD placement hint shown to users ("primary", "exif", "gps").
    pub exif_ifd: Option<&'static str>,
}

impl FieldSpec {
    pub fn namespace(&self) -> &'static str {
        match self.key.split('.').next() {
            Some("exif") => "exif",
            Some("pdf") => "pdf",
            Some("png") => "png",
            Some("xmp") => "xmp",
            Some("fs") => "fs",
            Some("file") => "file",
            Some("image") => "image",
            Some("audio") => "audio",
            Some("video") => "video",
            Some("office") => "office",
            Some("epub") => "epub",
            Some("archive") => "archive",
            Some("pe") => "pe",
            Some("font") => "font",
            Some("svg") => "svg",
            _ => "meta",
        }
    }
}

use FileKind::*;
const IMAGE_KINDS: &[FileKind] = &[Jpeg, Png, WebP, Tiff];
/// Kinds that carry pixel data and get image.* structural facts.
const PIXEL_KINDS: &[FileKind] = &[Jpeg, Png, WebP, Tiff, Gif];
const AUDIO_KINDS: &[FileKind] = &[Mp3, Flac, Ogg, M4a, Wav];
const VIDEO_KINDS: &[FileKind] = &[Mp4, Mkv, Avi];
const OFFICE_KINDS: &[FileKind] = &[Office];
const EPUB_KINDS: &[FileKind] = &[Epub];
const ARCHIVE_KINDS: &[FileKind] = &[Zip, Rar, SevenZ];
const PE_KINDS: &[FileKind] = &[Exe];
const FONT_KINDS: &[FileKind] = &[Font];
const SVG_KINDS: &[FileKind] = &[Svg];
const ALL: &[FileKind] = &[];

/// The canonical registry of known fields.
pub static FIELDS: &[FieldSpec] = &[
    // ---- EXIF -------------------------------------------------------------
    FieldSpec {
        key: "exif.image_description",
        label: "Image Description",
        description: "Free-text description of the image (ImageDescription tag).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Sunset over the Bosphorus"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.make",
        label: "Camera Make",
        description: "Manufacturer of the recording device (Make tag).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Canon"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.model",
        label: "Camera Model",
        description: "Model name of the recording device (Model tag).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("EOS R5"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.software",
        label: "Software",
        description: "Software that produced the file (Software tag).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Adobe Lightroom 7.0"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.artist",
        label: "Artist",
        description: "Creator of the image (Artist tag).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Jane Doe"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.copyright",
        label: "Copyright",
        description: "Copyright notice (Copyright tag).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("© 2026 Jane Doe"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.user_comment",
        label: "User Comment",
        description: "Arbitrary user comment stored in the Exif IFD (UserComment tag).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Shot during golden hour"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("exif"),
    },
    FieldSpec {
        key: "exif.datetime",
        label: "Date/Time",
        description: "File change date and time (DateTime tag). Accepts ISO-8601.",
        value_kind: ValueKind::DateTime,
        writable: true,
        example: Some("2026-03-15 10:30:00"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.datetime_original",
        label: "Date/Time Original",
        description: "When the image was captured (DateTimeOriginal tag). Accepts ISO-8601.",
        value_kind: ValueKind::DateTime,
        writable: true,
        example: Some("2026-03-15 10:30:00"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("exif"),
    },
    FieldSpec {
        key: "exif.datetime_digitized",
        label: "Date/Time Digitized",
        description: "When the image was digitized (DateTimeDigitized tag). Accepts ISO-8601.",
        value_kind: ValueKind::DateTime,
        writable: true,
        example: Some("2026-03-15 10:30:00"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("exif"),
    },
    FieldSpec {
        key: "exif.orientation",
        label: "Orientation",
        description: "Display orientation, 1-8 (Orientation tag). 1 = normal.",
        value_kind: ValueKind::Integer,
        writable: true,
        example: Some("1"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.x_resolution",
        label: "X Resolution",
        description: "Horizontal resolution in resolution units (XResolution tag).",
        value_kind: ValueKind::Rational,
        writable: true,
        example: Some("300"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.y_resolution",
        label: "Y Resolution",
        description: "Vertical resolution in resolution units (YResolution tag).",
        value_kind: ValueKind::Rational,
        writable: true,
        example: Some("300"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.resolution_unit",
        label: "Resolution Unit",
        description: "Unit for X/Y resolution (ResolutionUnit tag). 2 = inch, 3 = cm.",
        value_kind: ValueKind::Integer,
        writable: true,
        example: Some("2"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("primary"),
    },
    FieldSpec {
        key: "exif.exposure_time",
        label: "Exposure Time",
        description: "Shutter speed in seconds (ExposureTime tag), e.g. \"1/125\".",
        value_kind: ValueKind::Rational,
        writable: true,
        example: Some("1/125"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("exif"),
    },
    FieldSpec {
        key: "exif.f_number",
        label: "F Number",
        description: "Lens aperture (FNumber tag), e.g. \"5.6\" or \"56/10\".",
        value_kind: ValueKind::Rational,
        writable: true,
        example: Some("5.6"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("exif"),
    },
    FieldSpec {
        key: "exif.iso",
        label: "ISO",
        description: "Sensitivity (PhotographicSensitivity/ISO tag).",
        value_kind: ValueKind::Integer,
        writable: true,
        example: Some("400"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("exif"),
    },
    FieldSpec {
        key: "exif.focal_length",
        label: "Focal Length",
        description: "Focal length in mm (FocalLength tag).",
        value_kind: ValueKind::Rational,
        writable: true,
        example: Some("35"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("exif"),
    },
    FieldSpec {
        key: "exif.lens_model",
        label: "Lens Model",
        description: "Lens model name (LensModel tag).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("RF 24-105mm F4 L IS USM"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("exif"),
    },
    FieldSpec {
        key: "exif.gps_latitude",
        label: "GPS Latitude",
        description: "Latitude in decimal degrees; negative for south. Writes GPSLatitude + GPSLatitudeRef.",
        value_kind: ValueKind::GpsCoord,
        writable: true,
        example: Some("41.0082"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("gps"),
    },
    FieldSpec {
        key: "exif.gps_longitude",
        label: "GPS Longitude",
        description: "Longitude in decimal degrees; negative for west. Writes GPSLongitude + GPSLongitudeRef.",
        value_kind: ValueKind::GpsCoord,
        writable: true,
        example: Some("28.9784"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("gps"),
    },
    FieldSpec {
        key: "exif.gps_altitude",
        label: "GPS Altitude",
        description: "Altitude in meters; negative for below sea level. Writes GPSAltitude + GPSAltitudeRef.",
        value_kind: ValueKind::GpsAltitude,
        writable: true,
        example: Some("100"),
        kinds: IMAGE_KINDS,
        exif_ifd: Some("gps"),
    },
    // ---- PDF document info -------------------------------------------------
    FieldSpec {
        key: "pdf.title",
        label: "Title",
        description: "Document title (Info dictionary /Title).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Quarterly Report"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.author",
        label: "Author",
        description: "Document author (Info dictionary /Author).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Jane Doe"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.subject",
        label: "Subject",
        description: "Document subject (Info dictionary /Subject).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Q1 financial summary"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.keywords",
        label: "Keywords",
        description: "Comma-separated keywords (Info dictionary /Keywords).",
        value_kind: ValueKind::TextList,
        writable: true,
        example: Some("finance, quarterly, 2026"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.creator",
        label: "Creator",
        description: "Application that created the original document (/Creator).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Microsoft Word"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.producer",
        label: "Producer",
        description: "Application that produced the PDF (/Producer).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("metaedit 0.1"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.creation_date",
        label: "Creation Date",
        description: "PDF creation date (/CreationDate). Accepts ISO-8601 or PDF date format.",
        value_kind: ValueKind::DateTime,
        writable: true,
        example: Some("2026-03-15 10:30:00"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.mod_date",
        label: "Modification Date",
        description: "PDF modification date (/ModDate). Accepts ISO-8601 or PDF date format.",
        value_kind: ValueKind::DateTime,
        writable: true,
        example: Some("2026-03-15 10:30:00"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.trapped",
        label: "Trapped",
        description: "Trapping status (/Trapped): True, False, or Unknown.",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("False"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    // ---- PNG text chunks ---------------------------------------------------
    FieldSpec {
        key: "png.title",
        label: "Title",
        description: "PNG text chunk \"Title\".",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Sunset"),
        kinds: &[Png],
        exif_ifd: None,
    },
    FieldSpec {
        key: "png.author",
        label: "Author",
        description: "PNG text chunk \"Author\".",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Jane Doe"),
        kinds: &[Png],
        exif_ifd: None,
    },
    FieldSpec {
        key: "png.description",
        label: "Description",
        description: "PNG text chunk \"Description\".",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Rendered frame 42"),
        kinds: &[Png],
        exif_ifd: None,
    },
    FieldSpec {
        key: "png.copyright",
        label: "Copyright",
        description: "PNG text chunk \"Copyright\".",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("© 2026 Jane Doe"),
        kinds: &[Png],
        exif_ifd: None,
    },
    FieldSpec {
        key: "png.creation_time",
        label: "Creation Time",
        description: "PNG text chunk \"Creation Time\" (stored as text).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("2026-03-15 10:30:00"),
        kinds: &[Png],
        exif_ifd: None,
    },
    FieldSpec {
        key: "png.software",
        label: "Software",
        description: "PNG text chunk \"Software\".",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Blender 4.2"),
        kinds: &[Png],
        exif_ifd: None,
    },
    FieldSpec {
        key: "png.disclaimer",
        label: "Disclaimer",
        description: "PNG text chunk \"Disclaimer\".",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("For internal use only"),
        kinds: &[Png],
        exif_ifd: None,
    },
    FieldSpec {
        key: "png.warning",
        label: "Warning",
        description: "PNG text chunk \"Warning\".",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Draft render"),
        kinds: &[Png],
        exif_ifd: None,
    },
    FieldSpec {
        key: "png.source",
        label: "Source",
        description: "PNG text chunk \"Source\".",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Render farm node 3"),
        kinds: &[Png],
        exif_ifd: None,
    },
    FieldSpec {
        key: "png.comment",
        label: "Comment",
        description: "PNG text chunk \"Comment\".",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Post-processed"),
        kinds: &[Png],
        exif_ifd: None,
    },
    // ---- Filesystem ---------------------------------------------------------
    FieldSpec {
        key: "fs.modified",
        label: "Modified Time",
        description: "Last content-modification timestamp of the file.",
        value_kind: ValueKind::DateTime,
        writable: true,
        example: Some("2026-03-15 10:30:00"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "fs.accessed",
        label: "Accessed Time",
        description: "Last access (read) timestamp of the file.",
        value_kind: ValueKind::DateTime,
        writable: true,
        example: Some("2026-03-15 10:30:00"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "fs.created",
        label: "Created Time",
        description: "File creation timestamp. Writable on Windows; read-only elsewhere.",
        value_kind: ValueKind::DateTime,
        writable: true,
        example: Some("2026-03-15 10:30:00"),
        kinds: ALL,
        exif_ifd: None,
    },
    // ---- File facts (computed; name/dir/ext/readonly/size are writable) ---
    FieldSpec {
        key: "file.name",
        label: "File Name",
        description: "Base name of the file, including extension — setting it renames the file.",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("photo.jpg"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.directory",
        label: "Directory",
        description: "Parent directory of the file — setting it moves the file there.",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("C:/Pictures"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.size",
        label: "File Size",
        description: "Human-readable file size — on images re-encodes to reach the target (quality bisect, then downscale; growing pads after the end marker). Other files get raw truncate/zero-extend. Accepts '1.2 MB' style values.",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("1.2 MB"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.size_bytes",
        label: "File Size (bytes)",
        description: "Exact file size in bytes — on images re-encodes to reach the target; other files get raw truncate/zero-extend (may corrupt structured formats).",
        value_kind: ValueKind::Integer,
        writable: true,
        example: Some("1258291"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.type",
        label: "File Type",
        description: "Detected container type — on images, setting it transcodes to that format (jpeg, png, webp, tiff, gif) and renames the extension.",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("JPEG"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.extension",
        label: "File Extension",
        description: "File extension (lowercase) — setting it renames the file's extension.",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("jpg"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.mime_type",
        label: "MIME Type",
        description: "MIME type — on images, setting it transcodes to that format (image/jpeg, image/png, image/webp, image/tiff, image/gif) and renames the extension.",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("image/jpeg"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.permissions",
        label: "Permissions",
        description: "Access flags — set via 'Read & Write, hidden, archive' lists, '+hidden -archive' toggles (Windows) or octal modes like 644 (Unix).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Read & Write, archive"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.readonly",
        label: "Read-Only",
        description: "Whether the read-only attribute is set — setting it toggles the flag. Note: this says nothing about ACLs.",
        value_kind: ValueKind::Boolean,
        writable: true,
        example: Some("false"),
        kinds: ALL,
        exif_ifd: None,
    },
    // ---- Image structure (computed; width/height resize via re-encode) -----
    FieldSpec {
        key: "image.width",
        label: "Image Width",
        description: "Pixel width — content mode resizes and re-encodes (aspect kept when height unset; lossy for JPEG/WebP). Patch mode rewrites the declared dims only.",
        value_kind: ValueKind::Integer,
        writable: true,
        example: Some("4000"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.height",
        label: "Image Height",
        description: "Pixel height — content mode resizes and re-encodes (aspect kept when width unset; lossy for JPEG/WebP). Patch mode rewrites the declared dims only.",
        value_kind: ValueKind::Integer,
        writable: true,
        example: Some("3000"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.megapixels",
        label: "Megapixels",
        description: "width × height in megapixels — content mode resizes to that pixel count keeping aspect; patch mode rewrites the declared dims only.",
        value_kind: ValueKind::Decimal,
        writable: true,
        example: Some("12.0"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.bit_depth",
        label: "Bit Depth",
        description: "Bits per channel — content mode re-encodes (8 or 16; 16 needs PNG/TIFF). Patch mode rewrites the declared depth only.",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("8"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.color_type",
        label: "Color Type",
        description: "Color model — content mode re-encodes (grayscale, gray+alpha, rgb, rgba, indexed; alpha drops on JPEG). Patch mode rewrites the declared type where one exists (PNG/TIFF).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("RGBA"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.interlace",
        label: "Interlace",
        description: "Interlacing — content mode re-encodes (JPEG progressive, GIF flag). Patch mode flips the declared flag (PNG IHDR, JPEG SOF marker, GIF descriptor).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Non-Interlaced"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.compression",
        label: "Compression",
        description: "Compression — content mode re-encodes (PNG level, JPEG quality). Patch mode rewrites the declared tag (TIFF only — PNG/JPEG store none).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("Deflate"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    // ---- PDF structural facts (computed, read-only) -------------------------
    FieldSpec {
        key: "pdf.page_count",
        label: "Page Count",
        description: "Number of pages in the document.",
        value_kind: ValueKind::Integer,
        writable: false,
        example: Some("12"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.version",
        label: "PDF Version",
        description: "PDF specification version declared in the file header (%PDF-x.y).",
        value_kind: ValueKind::Text,
        writable: true,
        example: Some("1.7"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    FieldSpec {
        key: "pdf.encrypted",
        label: "Encrypted",
        description: "Whether the document is password-protected/encrypted.",
        value_kind: ValueKind::Boolean,
        writable: false,
        example: Some("false"),
        kinds: &[Pdf],
        exif_ifd: None,
    },
    // ---- XMP ----------------------------------------------------------------
    FieldSpec {
        key: "xmp.packet",
        label: "XMP Packet",
        description: "Raw XMP metadata packet — set to inject/replace it, remove to strip it. JPEG: APP1 segment, WebP: XMP chunk, PNG: XML:com.adobe.xmp iTXt, PDF: catalog Metadata stream.",
        value_kind: ValueKind::Raw,
        writable: true,
        example: Some("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF/></x:xmpmeta>"),
        kinds: &[Jpeg, Png, WebP, Pdf],
        exif_ifd: None,
    },
    // ---- AUDIO --------------------------------------------------------------
    FieldSpec { key: "audio.title", label: "Title", description: "Track title (ID3 TIT2 / Vorbis TITLE / MP4 ©nam).", value_kind: ValueKind::Text, writable: true, example: Some("Bohemian Rhapsody"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.artist", label: "Artist", description: "Track artist(s), comma separated.", value_kind: ValueKind::TextList, writable: true, example: Some("Queen"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.album", label: "Album", description: "Album name.", value_kind: ValueKind::Text, writable: true, example: Some("A Night at the Opera"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.album_artist", label: "Album Artist", description: "Artist credited for the whole album.", value_kind: ValueKind::Text, writable: true, example: Some("Queen"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.genre", label: "Genre", description: "Genre(s), comma separated.", value_kind: ValueKind::TextList, writable: true, example: Some("Rock"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.year", label: "Year", description: "Release year / recording date.", value_kind: ValueKind::Integer, writable: true, example: Some("1975"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.track", label: "Track Number", description: "Track number within the album.", value_kind: ValueKind::Integer, writable: true, example: Some("11"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.track_total", label: "Track Total", description: "Total number of tracks on the album.", value_kind: ValueKind::Integer, writable: true, example: Some("12"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.disc", label: "Disc Number", description: "Disc number for multi-disc releases.", value_kind: ValueKind::Integer, writable: true, example: Some("1"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.disc_total", label: "Disc Total", description: "Total number of discs.", value_kind: ValueKind::Integer, writable: true, example: Some("2"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.composer", label: "Composer", description: "Composer credit.", value_kind: ValueKind::Text, writable: true, example: Some("Freddie Mercury"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.comment", label: "Comment", description: "Free-text comment.", value_kind: ValueKind::Text, writable: true, example: Some("ripped from CD"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.copyright", label: "Copyright", description: "Copyright notice.", value_kind: ValueKind::Text, writable: true, example: Some("© 1975 EMI"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.encoder", label: "Encoder", description: "Software/hardware that encoded the file.", value_kind: ValueKind::Text, writable: true, example: Some("metaedit"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.lyrics", label: "Lyrics", description: "Unsynchronized lyrics text.", value_kind: ValueKind::Text, writable: true, example: None, kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.duration", label: "Duration", description: "Playback length, human readable. Stored declaration — writable on MP4 containers (m4a); derived on pcm streams.", value_kind: ValueKind::Text, writable: true, example: Some("5:55"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.duration_seconds", label: "Duration (seconds)", description: "Playback length in seconds. Stored declaration — writable on MP4 containers (m4a); derived on pcm streams.", value_kind: ValueKind::Decimal, writable: true, example: Some("355.1"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.bitrate_kbps", label: "Bitrate", description: "Overall bitrate in kbit/s.", value_kind: ValueKind::Integer, writable: false, example: Some("320"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.sample_rate_hz", label: "Sample Rate", description: "Sample rate in Hz.", value_kind: ValueKind::Integer, writable: false, example: Some("44100"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.channels", label: "Channels", description: "Number of audio channels.", value_kind: ValueKind::Integer, writable: false, example: Some("2"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.codec", label: "Codec", description: "Audio codec (mp3, flac, vorbis, aac, pcm…).", value_kind: ValueKind::Text, writable: false, example: Some("flac"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.tag_type", label: "Tag Type", description: "Metadata container used (ID3v2.4, VorbisComment, ilst…).", value_kind: ValueKind::Text, writable: false, example: Some("ID3v2.4"), kinds: AUDIO_KINDS, exif_ifd: None },
    FieldSpec { key: "audio.pictures", label: "Embedded Pictures", description: "Number of embedded pictures (album art).", value_kind: ValueKind::Integer, writable: false, example: Some("1"), kinds: AUDIO_KINDS, exif_ifd: None },
    // ---- VIDEO --------------------------------------------------------------
    FieldSpec { key: "video.title", label: "Title", description: "Video title.", value_kind: ValueKind::Text, writable: true, example: Some("Trip to Istanbul"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.artist", label: "Artist", description: "Artist / creator.", value_kind: ValueKind::Text, writable: true, example: Some("Jane"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.album", label: "Album", description: "Album the video belongs to.", value_kind: ValueKind::Text, writable: true, example: None, kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.genre", label: "Genre", description: "Genre.", value_kind: ValueKind::Text, writable: true, example: Some("Documentary"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.year", label: "Year", description: "Release year.", value_kind: ValueKind::Integer, writable: true, example: Some("2024"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.comment", label: "Comment", description: "Free-text comment.", value_kind: ValueKind::Text, writable: true, example: None, kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.description", label: "Description", description: "Long-form description / synopsis.", value_kind: ValueKind::Text, writable: true, example: None, kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.copyright", label: "Copyright", description: "Copyright notice.", value_kind: ValueKind::Text, writable: true, example: None, kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.encoder", label: "Encoder", description: "Encoding software.", value_kind: ValueKind::Text, writable: true, example: Some("HandBrake 1.7"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.duration_seconds", label: "Duration (seconds)", description: "Playback length in seconds. Stored declaration — patched in mvhd/avih/Segment Duration; stream untouched.", value_kind: ValueKind::Decimal, writable: true, example: Some("5420.4"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.duration", label: "Duration", description: "Playback length, human readable (also accepts h:mm:ss or seconds when writing). Stored declaration.", value_kind: ValueKind::Text, writable: true, example: Some("1:30:20"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.width", label: "Width", description: "Display width in pixels. Stored declaration — patched in tkhd/avih/PixelWidth; coded frames untouched.", value_kind: ValueKind::Integer, writable: true, example: Some("1920"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.height", label: "Height", description: "Display height in pixels. Stored declaration — patched in tkhd/avih/PixelHeight; coded frames untouched.", value_kind: ValueKind::Integer, writable: true, example: Some("1080"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.fps", label: "Frame Rate", description: "Average frames per second. Stored declaration — writable on AVI (avih) and MKV (DefaultDuration); MP4 keeps real timing in stts.", value_kind: ValueKind::Decimal, writable: true, example: Some("23.976"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.codec", label: "Codec", description: "Primary video codec (h264, hevc, vp9…).", value_kind: ValueKind::Text, writable: false, example: Some("h264"), kinds: VIDEO_KINDS, exif_ifd: None },
    FieldSpec { key: "video.tag_type", label: "Tag Type", description: "Metadata container used (ilst, EBML Tags, AVI INFO…).", value_kind: ValueKind::Text, writable: false, example: Some("MP4 ilst"), kinds: VIDEO_KINDS, exif_ifd: None },
    // ---- OFFICE ---------------------------------------------------------------
    FieldSpec { key: "office.title", label: "Title", description: "Document title (dc:title / core.xml).", value_kind: ValueKind::Text, writable: true, example: Some("Quarterly Report"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.subject", label: "Subject", description: "Document subject.", value_kind: ValueKind::Text, writable: true, example: None, kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.creator", label: "Creator", description: "Author of the document.", value_kind: ValueKind::Text, writable: true, example: Some("Jane Doe"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.keywords", label: "Keywords", description: "Keywords, comma separated.", value_kind: ValueKind::TextList, writable: true, example: Some("budget, q3"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.description", label: "Description", description: "Document description / comments.", value_kind: ValueKind::Text, writable: true, example: None, kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.last_modified_by", label: "Last Modified By", description: "Name of the last person to modify.", value_kind: ValueKind::Text, writable: true, example: None, kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.category", label: "Category", description: "Document category.", value_kind: ValueKind::Text, writable: true, example: None, kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.revision", label: "Revision", description: "Revision number.", value_kind: ValueKind::Integer, writable: true, example: Some("3"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.created", label: "Created", description: "Creation timestamp (dcterms:created).", value_kind: ValueKind::DateTime, writable: true, example: Some("2024-01-15 09:30:00"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.modified", label: "Modified", description: "Last-modified timestamp (dcterms:modified).", value_kind: ValueKind::DateTime, writable: true, example: Some("2024-01-20 14:00:00"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.flavor", label: "Office Flavor", description: "Document family (docx, xlsx, pptx, odt…).", value_kind: ValueKind::Text, writable: false, example: Some("docx"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.application", label: "Application", description: "Application that created the file (app.xml / meta:generator).", value_kind: ValueKind::Text, writable: true, example: Some("Microsoft Office Word"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.company", label: "Company", description: "Company name (app.xml, OOXML only).", value_kind: ValueKind::Text, writable: true, example: None, kinds: OFFICE_KINDS, exif_ifd: None },
    // app.xml statistics — stored declarations that Office displays in
    // File ▸ Properties; they routinely disagree with the real content.
    FieldSpec { key: "office.page_count", label: "Page Count", description: "Declared page count (app.xml Pages, OOXML only).", value_kind: ValueKind::Integer, writable: true, example: Some("42"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.word_count", label: "Word Count", description: "Declared word count (app.xml Words, OOXML only).", value_kind: ValueKind::Integer, writable: true, example: Some("1337"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.character_count", label: "Character Count", description: "Declared character count (app.xml Characters, OOXML only).", value_kind: ValueKind::Integer, writable: true, example: Some("9000"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.paragraph_count", label: "Paragraph Count", description: "Declared paragraph count (app.xml Paragraphs, OOXML only).", value_kind: ValueKind::Integer, writable: true, example: Some("128"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.slide_count", label: "Slide Count", description: "Declared slide count (app.xml Slides, OOXML only).", value_kind: ValueKind::Integer, writable: true, example: Some("24"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.line_count", label: "Line Count", description: "Declared line count (app.xml Lines, OOXML only).", value_kind: ValueKind::Integer, writable: true, example: Some("512"), kinds: OFFICE_KINDS, exif_ifd: None },
    FieldSpec { key: "office.total_editing_time", label: "Total Editing Time", description: "Declared cumulative editing time in minutes (app.xml TotalTime, OOXML only).", value_kind: ValueKind::Integer, writable: true, example: Some("480"), kinds: OFFICE_KINDS, exif_ifd: None },
    // ---- EPUB -----------------------------------------------------------------
    FieldSpec { key: "epub.title", label: "Title", description: "dc:title in the OPF package document.", value_kind: ValueKind::Text, writable: true, example: Some("The Odyssey"), kinds: EPUB_KINDS, exif_ifd: None },
    FieldSpec { key: "epub.creator", label: "Creator", description: "dc:creator — primary author.", value_kind: ValueKind::Text, writable: true, example: Some("Homer"), kinds: EPUB_KINDS, exif_ifd: None },
    FieldSpec { key: "epub.language", label: "Language", description: "dc:language (RFC 5646 code).", value_kind: ValueKind::Text, writable: true, example: Some("en"), kinds: EPUB_KINDS, exif_ifd: None },
    FieldSpec { key: "epub.publisher", label: "Publisher", description: "dc:publisher.", value_kind: ValueKind::Text, writable: true, example: None, kinds: EPUB_KINDS, exif_ifd: None },
    FieldSpec { key: "epub.description", label: "Description", description: "dc:description.", value_kind: ValueKind::Text, writable: true, example: None, kinds: EPUB_KINDS, exif_ifd: None },
    FieldSpec { key: "epub.subject", label: "Subject", description: "dc:subject — topics, comma separated.", value_kind: ValueKind::TextList, writable: true, example: Some("epic, greek"), kinds: EPUB_KINDS, exif_ifd: None },
    FieldSpec { key: "epub.identifier", label: "Identifier", description: "dc:identifier (ISBN, UUID…).", value_kind: ValueKind::Text, writable: true, example: Some("urn:uuid:…"), kinds: EPUB_KINDS, exif_ifd: None },
    FieldSpec { key: "epub.rights", label: "Rights", description: "dc:rights — rights statement.", value_kind: ValueKind::Text, writable: true, example: Some("Public domain"), kinds: EPUB_KINDS, exif_ifd: None },
    FieldSpec { key: "epub.date", label: "Date", description: "dc:date — publication date.", value_kind: ValueKind::DateTime, writable: true, example: Some("2020-05-01"), kinds: EPUB_KINDS, exif_ifd: None },
    // ---- ARCHIVE --------------------------------------------------------------
    FieldSpec { key: "archive.comment", label: "Archive Comment", description: "Archive-level comment stored in the EOCD (ZIP) or archive header.", value_kind: ValueKind::Text, writable: true, example: Some("backup from 2024"), kinds: ARCHIVE_KINDS, exif_ifd: None },
    FieldSpec { key: "archive.format", label: "Archive Format", description: "Container format and version (ZIP, RAR4, RAR5, 7z).", value_kind: ValueKind::Text, writable: false, example: Some("ZIP"), kinds: ARCHIVE_KINDS, exif_ifd: None },
    FieldSpec { key: "archive.file_count", label: "File Count", description: "Number of stored entries.", value_kind: ValueKind::Integer, writable: false, example: Some("42"), kinds: ARCHIVE_KINDS, exif_ifd: None },
    FieldSpec { key: "archive.compressed_size", label: "Compressed Size", description: "Total compressed size of all entries.", value_kind: ValueKind::Integer, writable: false, example: Some("1048576"), kinds: ARCHIVE_KINDS, exif_ifd: None },
    FieldSpec { key: "archive.uncompressed_size", label: "Uncompressed Size", description: "Total uncompressed size of all entries.", value_kind: ValueKind::Integer, writable: false, example: Some("2097152"), kinds: ARCHIVE_KINDS, exif_ifd: None },
    // ---- PE executables (read-only) --------------------------------------------
    FieldSpec { key: "pe.file_description", label: "File Description", description: "VERSIONINFO FileDescription.", value_kind: ValueKind::Text, writable: false, example: Some("metaedit GUI"), kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.product_name", label: "Product Name", description: "VERSIONINFO ProductName.", value_kind: ValueKind::Text, writable: false, example: Some("metaedit"), kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.company_name", label: "Company Name", description: "VERSIONINFO CompanyName.", value_kind: ValueKind::Text, writable: false, example: None, kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.file_version", label: "File Version", description: "VERSIONINFO FileVersion string.", value_kind: ValueKind::Text, writable: false, example: Some("0.1.0.0"), kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.product_version", label: "Product Version", description: "VERSIONINFO ProductVersion string.", value_kind: ValueKind::Text, writable: false, example: None, kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.original_filename", label: "Original Filename", description: "VERSIONINFO OriginalFilename.", value_kind: ValueKind::Text, writable: false, example: None, kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.internal_name", label: "Internal Name", description: "VERSIONINFO InternalName.", value_kind: ValueKind::Text, writable: false, example: None, kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.legal_copyright", label: "Legal Copyright", description: "VERSIONINFO LegalCopyright.", value_kind: ValueKind::Text, writable: false, example: Some("MIT License"), kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.machine", label: "Machine", description: "Target CPU architecture (x86_64, ARM64…).", value_kind: ValueKind::Text, writable: false, example: Some("x86_64"), kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.subsystem", label: "Subsystem", description: "Required subsystem (console / GUI / EFI).", value_kind: ValueKind::Text, writable: false, example: Some("Windows GUI"), kinds: PE_KINDS, exif_ifd: None },
    FieldSpec { key: "pe.image_type", label: "Image Type", description: "PE32 / PE32+ / ROM, plus EXE vs DLL.", value_kind: ValueKind::Text, writable: false, example: Some("PE32+ executable"), kinds: PE_KINDS, exif_ifd: None },
    // ---- Fonts — sfnt `name` table strings are rewritten with checksum fixups ---
    FieldSpec { key: "font.family", label: "Font Family", description: "Typographic family name (name IDs 16 and 1 are written together).", value_kind: ValueKind::Text, writable: true, example: Some("Segoe UI"), kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.subfamily", label: "Subfamily", description: "Style within the family (name IDs 17 and 2).", value_kind: ValueKind::Text, writable: true, example: Some("Regular"), kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.full_name", label: "Full Name", description: "Full font name (name ID 4).", value_kind: ValueKind::Text, writable: true, example: Some("Segoe UI Regular"), kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.postscript_name", label: "PostScript Name", description: "PostScript name (name ID 6).", value_kind: ValueKind::Text, writable: true, example: Some("SegoeUI"), kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.version", label: "Version", description: "Version string (name ID 5).", value_kind: ValueKind::Text, writable: true, example: Some("Version 5.62"), kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.copyright", label: "Copyright", description: "Copyright notice (name ID 0).", value_kind: ValueKind::Text, writable: true, example: None, kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.designer", label: "Designer", description: "Designer (name ID 9).", value_kind: ValueKind::Text, writable: true, example: None, kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.vendor", label: "Vendor", description: "Manufacturer/vendor (name ID 8).", value_kind: ValueKind::Text, writable: true, example: Some("Microsoft Corporation"), kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.description", label: "Description", description: "Description (name ID 10).", value_kind: ValueKind::Text, writable: true, example: None, kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.units_per_em", label: "Units Per Em", description: "Design units per em (head table). Stored declaration — patched with checksum fixup; rasterizers rescale to the declared grid.", value_kind: ValueKind::Integer, writable: true, example: Some("2048"), kinds: FONT_KINDS, exif_ifd: None },
    FieldSpec { key: "font.format", label: "Format", description: "SFNT flavor (TrueType, OpenType/CFF, collection).", value_kind: ValueKind::Text, writable: false, example: Some("TrueType"), kinds: FONT_KINDS, exif_ifd: None },
    // ---- SVG --------------------------------------------------------------------
    FieldSpec { key: "svg.title", label: "Title", description: "<title> element inside the svg root.", value_kind: ValueKind::Text, writable: true, example: Some("logo"), kinds: SVG_KINDS, exif_ifd: None },
    FieldSpec { key: "svg.description", label: "Description", description: "<desc> element inside the svg root.", value_kind: ValueKind::Text, writable: true, example: None, kinds: SVG_KINDS, exif_ifd: None },
    FieldSpec { key: "svg.creator", label: "Creator", description: "dc:creator inside <metadata>.", value_kind: ValueKind::Text, writable: true, example: None, kinds: SVG_KINDS, exif_ifd: None },
    FieldSpec { key: "svg.width", label: "Width", description: "Declared width attribute on the root element.", value_kind: ValueKind::Text, writable: true, example: Some("640"), kinds: SVG_KINDS, exif_ifd: None },
    FieldSpec { key: "svg.height", label: "Height", description: "Declared height attribute on the root element.", value_kind: ValueKind::Text, writable: true, example: Some("480"), kinds: SVG_KINDS, exif_ifd: None },
    FieldSpec { key: "svg.viewbox", label: "ViewBox", description: "viewBox attribute value on the root element.", value_kind: ValueKind::Text, writable: true, example: Some("0 0 640 480"), kinds: SVG_KINDS, exif_ifd: None },
];

pub fn all_fields() -> &'static [FieldSpec] {
    FIELDS
}

pub fn field_spec(key: &str) -> Option<&'static FieldSpec> {
    FIELDS.iter().find(|f| f.key == key)
}

pub fn fields_for_kind(kind: FileKind) -> Vec<&'static FieldSpec> {
    FIELDS
        .iter()
        .filter(|f| f.kinds.is_empty() || f.kinds.contains(&kind))
        .collect()
}

// ---------------------------------------------------------------------------
// Value parsing helpers shared by providers.
// ---------------------------------------------------------------------------

use crate::error::{ErrorCode, MetaError, Result};
use chrono::{NaiveDate, NaiveDateTime};

/// Parse user input into a naive datetime. Accepts:
///   "YYYY-MM-DD HH:MM:SS", "YYYY-MM-DDTHH:MM:SS", "YYYY-MM-DD HH:MM",
///   "YYYY-MM-DD", EXIF "YYYY:MM:DD HH:MM:SS", and PDF "D:YYYYMMDDHHmmSS...".
pub fn parse_datetime(raw: &str) -> Result<NaiveDateTime> {
    let s = raw.trim();
    let formats = [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M",
        "%Y:%m:%d %H:%M:%S",
        "%Y-%m-%d",
    ];
    for f in formats {
        if let Ok(dt) = NaiveDateTime::parse_from_str(s, f) {
            return Ok(dt);
        }
    }
    // date-only forms land at midnight — NaiveDateTime can't parse these
    for f in ["%Y-%m-%d", "%Y-%m", "%Y"] {
        if let Ok(d) = NaiveDate::parse_from_str(s, f) {
            return Ok(d.and_hms_opt(0, 0, 0).unwrap());
        }
    }
    if let Some(rest) = s.strip_prefix("D:") {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() >= 14 {
            if let Ok(dt) = NaiveDateTime::parse_from_str(&digits[..14], "%Y%m%d%H%M%S") {
                return Ok(dt);
            }
        }
    }
    Err(MetaError::new(
        ErrorCode::InvalidValue,
        format!("unrecognized datetime: {raw:?}"),
    )
    .with_hint("use 'YYYY-MM-DD HH:MM:SS', ISO-8601, or 'YYYY:MM:DD HH:MM:SS'"))
}

/// EXIF stores datetimes as "YYYY:MM:DD HH:MM:SS".
pub fn format_exif_datetime(dt: &NaiveDateTime) -> String {
    dt.format("%Y:%m:%d %H:%M:%S").to_string()
}

/// PDF stores datetimes as "D:YYYYMMDDHHmmSSOHH'mm'" — we emit UTC.
pub fn format_pdf_datetime(dt: &NaiveDateTime) -> String {
    dt.format("D:%Y%m%d%H%M%SZ").to_string().replace("Z", "+00'00'")
}

/// Display format shown to users.
pub fn format_display_datetime(dt: &NaiveDateTime) -> String {
    dt.format("%Y-%m-%d %H:%M:%S").to_string()
}

/// Parse "n/d" or decimal into a reduced (num, den) pair.
pub fn parse_rational(raw: &str) -> Result<(u32, u32)> {
    let s = raw.trim();
    if let Some((a, b)) = s.split_once('/') {
        let num: u32 = a.trim().parse().map_err(|_| {
            MetaError::new(ErrorCode::InvalidValue, format!("bad rational numerator in {raw:?}"))
        })?;
        let den: u32 = b.trim().parse().map_err(|_| {
            MetaError::new(ErrorCode::InvalidValue, format!("bad rational denominator in {raw:?}"))
        })?;
        if den == 0 {
            return Err(MetaError::new(ErrorCode::InvalidValue, "denominator cannot be 0"));
        }
        return Ok((num, den));
    }
    let f: f64 = s.parse().map_err(|_| {
        MetaError::new(ErrorCode::InvalidValue, format!("expected number or n/d, got {raw:?}"))
            .with_hint("examples: '300', '5.6', '1/125'")
    })?;
    if !(f.is_finite() && f >= 0.0) {
        return Err(MetaError::new(ErrorCode::InvalidValue, format!("bad rational {raw:?}")));
    }
    // Fixed-point approximation good to ~6 decimals.
    let den = 1_000_000u32;
    let num = (f * den as f64).round() as u64;
    let g = gcd(num, den as u64);
    Ok(((num / g) as u32, (den as u64 / g) as u32))
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// Convert decimal degrees to (ref, [deg, min, sec]) rationals for GPS tags.
/// `lat`: true for latitude (N/S), false for longitude (E/W).
pub fn decimal_to_dms(decimal: f64, lat: bool) -> ([u8; 1], [(u32, u32); 3]) {
    let abs = decimal.abs();
    let deg = abs.floor();
    let rem = (abs - deg) * 60.0;
    let min = rem.floor();
    let sec = (rem - min) * 60.0;
    let reference = if lat {
        if decimal >= 0.0 { *b"N" } else { *b"S" }
    } else if decimal >= 0.0 {
        *b"E"
    } else {
        *b"W"
    };
    (
        reference,
        [
            (deg as u32, 1),
            (min as u32, 1),
            ((sec * 10_000.0).round() as u32, 10_000),
        ],
    )
}

/// Display DMS rationals + ref as a decimal-degrees string.
pub fn dms_to_decimal(dms: &[(u32, u32)], reference: &str) -> f64 {
    let val = |r: &(u32, u32)| r.0 as f64 / r.1.max(1) as f64;
    let mut deg = val(&dms[0]) + val(&dms[1]) / 60.0 + val(&dms[2]) / 3600.0;
    if reference.starts_with('S') || reference.starts_with('W') {
        deg = -deg;
    }
    deg
}
