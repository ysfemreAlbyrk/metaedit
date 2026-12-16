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
            _ => "meta",
        }
    }
}

use FileKind::*;
const IMAGE_KINDS: &[FileKind] = &[Jpeg, Png, WebP, Tiff];
/// Kinds that carry pixel data and get image.* structural facts.
const PIXEL_KINDS: &[FileKind] = &[Jpeg, Png, WebP, Tiff, Gif];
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
    // ---- File facts (computed, read-only) -----------------------------------
    FieldSpec {
        key: "file.name",
        label: "File Name",
        description: "Base name of the file, including extension.",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("photo.jpg"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.directory",
        label: "Directory",
        description: "Parent directory of the file.",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("C:/Pictures"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.size",
        label: "File Size",
        description: "Human-readable file size.",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("1.2 MB"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.size_bytes",
        label: "File Size (bytes)",
        description: "Exact file size in bytes.",
        value_kind: ValueKind::Integer,
        writable: false,
        example: Some("1258291"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.type",
        label: "File Type",
        description: "Detected container type (magic bytes first, then extension).",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("JPEG"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.extension",
        label: "File Extension",
        description: "File extension (lowercase), or the canonical extension of the detected type.",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("jpg"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.mime_type",
        label: "MIME Type",
        description: "MIME type derived from the detected file type.",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("image/jpeg"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.permissions",
        label: "Permissions",
        description: "Access flags: 'Read & Write' or 'Read-only' plus attributes \
                      (hidden, system, archive, compressed, encrypted, reparse point).",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("Read & Write, archive"),
        kinds: ALL,
        exif_ifd: None,
    },
    FieldSpec {
        key: "file.readonly",
        label: "Read-Only",
        description: "Whether the read-only attribute is set. Note: this says nothing about ACLs.",
        value_kind: ValueKind::Boolean,
        writable: false,
        example: Some("false"),
        kinds: ALL,
        exif_ifd: None,
    },
    // ---- Image structure (computed, read-only) ------------------------------
    FieldSpec {
        key: "image.width",
        label: "Image Width",
        description: "Pixel width, parsed from the image header.",
        value_kind: ValueKind::Integer,
        writable: false,
        example: Some("4000"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.height",
        label: "Image Height",
        description: "Pixel height, parsed from the image header.",
        value_kind: ValueKind::Integer,
        writable: false,
        example: Some("3000"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.megapixels",
        label: "Megapixels",
        description: "width × height in megapixels.",
        value_kind: ValueKind::Decimal,
        writable: false,
        example: Some("12.0"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.bit_depth",
        label: "Bit Depth",
        description: "Bits per sample/channel (per-channel list when they differ).",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("8"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.color_type",
        label: "Color Type",
        description: "Color model of the pixel data (e.g. RGB, RGBA, Indexed, YCbCr, CMYK).",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("RGBA"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.interlace",
        label: "Interlace",
        description: "Interlacing: 'Non-Interlaced', 'Adam7' (PNG), 'Progressive' (JPEG), \
                      'Interlaced' (GIF), 'Chunky/Planar' (TIFF).",
        value_kind: ValueKind::Text,
        writable: false,
        example: Some("Non-Interlaced"),
        kinds: PIXEL_KINDS,
        exif_ifd: None,
    },
    FieldSpec {
        key: "image.compression",
        label: "Compression",
        description: "Compression scheme of the pixel data (e.g. 'JPEG (baseline)', \
                      'Deflate', 'VP8 (lossy)', 'LZW').",
        value_kind: ValueKind::Text,
        writable: false,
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
        description: "PDF specification version declared in the file header.",
        value_kind: ValueKind::Text,
        writable: false,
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
    // ---- XMP (read-only) ----------------------------------------------------
    FieldSpec {
        key: "xmp.packet",
        label: "XMP Packet",
        description: "Raw XMP metadata stream embedded in the file (read-only for now).",
        value_kind: ValueKind::Raw,
        writable: false,
        example: None,
        kinds: &[Pdf],
        exif_ifd: None,
    },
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
use chrono::NaiveDateTime;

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
    if s.starts_with("D:") {
        let digits: String = s[2..].chars().take_while(|c| c.is_ascii_digit()).collect();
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
