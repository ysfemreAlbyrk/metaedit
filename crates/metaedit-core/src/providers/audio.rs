//! Audio metadata via lofty: ID3v2 / ID3v1 / APE / VorbisComment / ilst / RIFF INFO.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use lofty::config::WriteOptions;
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::probe::Probe;
use lofty::tag::{ItemKey, Tag, TagType};

use crate::detect::FileKind;
use crate::error::{ErrorCode, MetaError, Result};
use crate::model::{FieldEdit, FieldOutcome, FieldStatus, MetaField};
use crate::providers::video;
use crate::schema;

/// audio.* key -> lofty ItemKey. Read-only fields are absent on purpose.
fn item_key_for(key: &str) -> Option<ItemKey> {
    Some(match key {
        "audio.title" => ItemKey::TrackTitle,
        "audio.artist" => ItemKey::TrackArtist,
        "audio.album" => ItemKey::AlbumTitle,
        "audio.album_artist" => ItemKey::AlbumArtist,
        "audio.genre" => ItemKey::Genre,
        "audio.year" => ItemKey::RecordingDate,
        "audio.track" => ItemKey::TrackNumber,
        "audio.track_total" => ItemKey::TrackTotal,
        "audio.disc" => ItemKey::DiscNumber,
        "audio.disc_total" => ItemKey::DiscTotal,
        "audio.composer" => ItemKey::Composer,
        "audio.comment" => ItemKey::Comment,
        "audio.copyright" => ItemKey::CopyrightMessage,
        "audio.encoder" => ItemKey::EncoderSoftware,
        "audio.lyrics" => ItemKey::UnsyncLyrics,
        _ => return None,
    })
}

/// Item keys to try when *reading* a field, in order. Some formats read back
/// under a different key than they were written (ID3v2 writes TSSE for
/// EncoderSoftware but maps it back to EncoderSettings on read).
fn read_keys_for(key: &str) -> Option<&'static [ItemKey]> {
    Some(match key {
        "audio.title" => &[ItemKey::TrackTitle],
        "audio.artist" => &[ItemKey::TrackArtist],
        "audio.album" => &[ItemKey::AlbumTitle],
        "audio.album_artist" => &[ItemKey::AlbumArtist],
        "audio.genre" => &[ItemKey::Genre],
        "audio.year" => &[ItemKey::RecordingDate, ItemKey::Year],
        "audio.track" => &[ItemKey::TrackNumber],
        "audio.track_total" => &[ItemKey::TrackTotal],
        "audio.disc" => &[ItemKey::DiscNumber],
        "audio.disc_total" => &[ItemKey::DiscTotal],
        "audio.composer" => &[ItemKey::Composer],
        "audio.comment" => &[ItemKey::Comment],
        "audio.copyright" => &[ItemKey::CopyrightMessage],
        "audio.encoder" => &[ItemKey::EncoderSoftware, ItemKey::EncoderSettings],
        "audio.lyrics" => &[ItemKey::UnsyncLyrics, ItemKey::Lyrics],
        _ => return None,
    })
}

const WRITABLE_KEYS: &[&str] = &[
    "audio.title",
    "audio.artist",
    "audio.album",
    "audio.album_artist",
    "audio.genre",
    "audio.year",
    "audio.track",
    "audio.track_total",
    "audio.disc",
    "audio.disc_total",
    "audio.composer",
    "audio.comment",
    "audio.copyright",
    "audio.encoder",
    "audio.lyrics",
];

fn lofty_err(e: lofty::error::FileParseError, path: &Path) -> MetaError {
    if e.is_unknown_format() {
        MetaError::new(
            ErrorCode::UnsupportedFileType,
            format!("{}: unrecognized audio format", path.display()),
        )
    } else {
        MetaError::new(
            ErrorCode::CorruptFile,
            format!("{}: cannot parse audio file: {e}", path.display()),
        )
    }
}

/// Read a file, guessing the container type from content (extension fallthrough).
fn read_tagged(path: &Path) -> Result<TaggedFile> {
    Probe::open(path)
        .map_err(|e| lofty_err(e, path))?
        .guess_file_type()
        .map_err(|e| MetaError::io(e, path))?
        .read()
        .map_err(|e| lofty_err(e, path))
}

/// The tag to display: primary tag, else the first one present.
fn display_tag(tagged: &TaggedFile) -> Option<&Tag> {
    tagged.primary_tag().or_else(|| tagged.first_tag())
}

/// Joined text value for an item key (multi-value items joined with ", ").
fn joined_value(tag: &Tag, key: ItemKey) -> Option<String> {
    let mut vals = tag.get_strings(key);
    let first = vals.next()?;
    let mut s = first.to_string();
    for v in vals {
        s.push_str(", ");
        s.push_str(v);
    }
    Some(s)
}

fn tag_type_name(t: TagType) -> &'static str {
    match t {
        TagType::Ape => "APEv2",
        TagType::DffText => "DFF text",
        TagType::Id3v1 => "ID3v1",
        TagType::Id3v2 => "ID3v2",
        TagType::Lyrics3 => "Lyrics3",
        TagType::Lyrics3v2 => "Lyrics3v2",
        TagType::Mp4Ilst => "MP4 ilst",
        TagType::VorbisComments => "VorbisComment",
        TagType::RiffInfo => "RIFF INFO",
        TagType::AiffText => "AIFF text",
        _ => "other",
    }
}

fn codec_name(t: FileType) -> &'static str {
    match t {
        FileType::Aac => "aac",
        FileType::Aiff => "aiff",
        FileType::Ape => "ape",
        FileType::Dff | FileType::Dsf => "dsd",
        FileType::Flac => "flac",
        FileType::Mpeg => "mp3",
        FileType::Mp4 => "aac",
        FileType::Mpc => "musepack",
        FileType::Opus => "opus",
        FileType::Vorbis => "vorbis",
        FileType::Speex => "speex",
        FileType::Wav => "pcm",
        FileType::WavPack => "wavpack",
        _ => "unknown",
    }
}

fn format_duration(d: std::time::Duration) -> String {
    let total = d.as_secs();
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

fn push(fields: &mut Vec<MetaField>, key: &str, value: Option<String>) {
    let Some(value) = value else { return };
    if value.is_empty() {
        return;
    }
    let Some(spec) = schema::field_spec(key) else { return };
    let mut f = MetaField::absent(spec);
    f.value = Some(value);
    fields.push(f);
}

pub fn read(path: &Path) -> Result<Vec<MetaField>> {
    let tagged = read_tagged(path)?;
    let mut fields = Vec::new();

    if let Some(tag) = display_tag(&tagged) {
        for &key in WRITABLE_KEYS {
            let Some(iks) = read_keys_for(key) else { continue };
            let value = iks.iter().find_map(|&ik| joined_value(tag, ik));
            push(&mut fields, key, value);
        }
    }

    // -- audio properties ---------------------------------------------------
    let props = tagged.properties();
    let dur = props.duration();
    if !dur.is_zero() {
        push(&mut fields, "audio.duration", Some(format_duration(dur)));
        let secs = format!("{:.3}", dur.as_secs_f64());
        let secs = secs.trim_end_matches('0').trim_end_matches('.').to_string();
        push(&mut fields, "audio.duration_seconds", Some(secs));
    }
    push(
        &mut fields,
        "audio.bitrate_kbps",
        props
            .audio_bitrate()
            .filter(|&b| b > 0)
            .or(props.overall_bitrate())
            .map(|b| b.to_string()),
    );
    push(
        &mut fields,
        "audio.sample_rate_hz",
        props.sample_rate().map(|r| r.to_string()),
    );
    push(
        &mut fields,
        "audio.channels",
        props.channels().map(|c| c.to_string()),
    );
    push(
        &mut fields,
        "audio.codec",
        Some(codec_name(tagged.file_type()).to_string()),
    );

    let types: Vec<&str> = tagged.tag_types().map(tag_type_name).collect();
    if !types.is_empty() {
        push(&mut fields, "audio.tag_type", Some(types.join(" + ")));
    }

    let pictures: usize = tagged.tags().iter().map(|t| t.pictures().len()).sum();
    if pictures > 0 {
        push(&mut fields, "audio.pictures", Some(pictures.to_string()));
    }

    Ok(fields)
}

// ---------------------------------------------------------------------------
// apply
// ---------------------------------------------------------------------------

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_file_for(kind: FileKind) -> PathBuf {
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!(
        "metaedit-audio-{}-{}.{}",
        std::process::id(),
        n,
        kind.as_str()
    ))
}

/// Make sure a primary tag exists so edits have somewhere to land.
fn ensure_primary_tag(tagged: &mut TaggedFile) {
    if tagged.primary_tag().is_none() {
        let tag = Tag::new(tagged.primary_tag_type());
        tagged.insert_tag(tag);
    }
}

fn set_item(tag: &mut Tag, key: ItemKey, value: &str) -> bool {
    if key == ItemKey::RecordingDate {
        // keep Year / RecordingDate in sync like Accessor::set_date
        tag.remove_key(ItemKey::Year);
    }
    tag.insert_text(key, value.to_string())
}

fn remove_item(tag: &mut Tag, key: ItemKey) {
    tag.remove_key(key);
    if key == ItemKey::RecordingDate {
        tag.remove_key(ItemKey::Year);
    }
}

/// Old values come from whatever tag a reader would see.
fn old_value(tagged: &TaggedFile, key: &str) -> Option<String> {
    let tag = display_tag(tagged)?;
    let iks = read_keys_for(key)?;
    iks.iter().find_map(|&ik| joined_value(tag, ik))
}

fn apply_inner(path: &Path, edits: &[FieldEdit]) -> Result<Vec<FieldOutcome>> {
    let mut tagged = read_tagged(path)?;

    ensure_primary_tag(&mut tagged);
    let tag_name = tag_type_name(tagged.primary_tag_type());

    let mut outcomes = Vec::new();
    for edit in edits {
        let Some(ik) = item_key_for(&edit.key) else {
            outcomes.push(FieldOutcome {
                key: edit.key.clone(),
                status: FieldStatus::Failed,
                old: None,
                new: edit.value.clone(),
                message: Some("read-only or unknown audio field".into()),
            });
            continue;
        };
        let old = old_value(&tagged, &edit.key);
        let Some(tag) = tagged.primary_tag_mut() else {
            outcomes.push(FieldOutcome {
                key: edit.key.clone(),
                status: FieldStatus::Failed,
                old,
                new: edit.value.clone(),
                message: Some("file has no writable tag".into()),
            });
            continue;
        };

        match edit.value.as_deref() {
            None => {
                remove_item(tag, ik);
                outcomes.push(FieldOutcome {
                    key: edit.key.clone(),
                    status: if old.is_some() {
                        FieldStatus::Removed
                    } else {
                        FieldStatus::Unchanged
                    },
                    old,
                    new: None,
                    message: None,
                });
            }
            Some(v) => {
                if !set_item(tag, ik, v) {
                    outcomes.push(FieldOutcome {
                        key: edit.key.clone(),
                        status: FieldStatus::Failed,
                        old,
                        new: edit.value.clone(),
                        message: Some(format!(
                            "field is not supported by {tag_name} tags"
                        )),
                    });
                    continue;
                }
                outcomes.push(FieldOutcome {
                    key: edit.key.clone(),
                    status: if old.as_deref() == Some(v) {
                        FieldStatus::Unchanged
                    } else {
                        FieldStatus::Applied
                    },
                    old,
                    new: edit.value.clone(),
                    message: None,
                });
            }
        }
    }

    tagged
        .save_to_path(path, WriteOptions::default())
        .map_err(|e| {
            MetaError::new(
                ErrorCode::WriteFailed,
                format!("cannot write audio tags: {e}"),
            )
        })?;
    Ok(outcomes)
}

pub fn apply(
    kind: FileKind,
    bytes: &[u8],
    edits: &[FieldEdit],
) -> Result<(Vec<u8>, Vec<FieldOutcome>)> {
    // `audio.duration*` is a stored declaration only on MP4 containers
    // (mvhd atom) — route it to the video patcher. On PCM/stream formats
    // duration is derived from the bitstream; nothing is stored to poke.
    let (dur, rest): (Vec<_>, Vec<_>) = edits
        .iter()
        .cloned()
        .partition(|e| matches!(e.key.as_str(), "audio.duration" | "audio.duration_seconds"));
    let mut outcomes = Vec::new();
    let mut bytes_out = bytes.to_vec();
    if !dur.is_empty() {
        if kind == FileKind::M4a {
            let (b, o) = video::patch_m4a_duration(&bytes_out, &dur)?;
            bytes_out = b;
            outcomes.extend(o);
        } else {
            for e in &dur {
                outcomes.push(FieldOutcome {
                    key: e.key.clone(),
                    status: FieldStatus::Failed,
                    old: None,
                    new: e.value.clone(),
                    message: Some(
                        "duration isn't a stored field on this format — it's derived from \
                         the stream length / bitrate, so it can't be declared falsely"
                            .into(),
                    ),
                });
            }
        }
    }
    if rest.is_empty() {
        return Ok((bytes_out, outcomes));
    }
    // lofty works on paths, so stage the bytes in a temp file with the right
    // extension, let it rewrite tags in place, then read the result back.
    let tmp = temp_file_for(kind);
    std::fs::write(&tmp, &bytes_out).map_err(|e| MetaError::io(e, &tmp))?;
    let o = apply_inner(&tmp, &rest);
    let new_bytes = std::fs::read(&tmp).map_err(|e| MetaError::io(e, &tmp));
    let _ = std::fs::remove_file(&tmp);
    bytes_out = new_bytes?;
    outcomes.extend(o?);
    Ok((bytes_out, outcomes))
}
