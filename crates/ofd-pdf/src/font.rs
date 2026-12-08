//! OpenType (TrueType & CFF) font subsetting and PDF Type0/CIDFont embedding
//! with `/ToUnicode` CMap so exported CJK text is 100% searchable and copyable.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Finish, Name, Pdf, Rect, Ref, Str};
use skrifa::instance::{LocationRef, Size};
use skrifa::raw::{types::Tag, TableProvider};
use skrifa::string::StringId;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use subsetter::GlyphRemapper;

use crate::{PdfError, Result};

/// A subsetted font ready to be embedded into a [`Pdf`] and referenced by `Tf` / `Tj`.
pub(crate) struct PreparedFont {
    pub postscript_name: String,
    pub is_cff: bool,
    pub units_per_em: u16,
    pub ascent: i16,
    pub descent: i16,
    pub bbox: [i16; 4],
    /// Subsetted font payload to embed: raw `CFF ` table if `is_cff`, else full subset TTF.
    pub font_stream: Vec<u8>,
    /// Original char -> remapped CID/GID (16-bit big-endian for Identity-H).
    pub char_to_cid: HashMap<char, u16>,
    /// Remapped CID/GID -> (unicode scalar, advance width in 1000-unit PDF glyph space).
    pub cid_info: BTreeMap<u16, (Option<char>, f32)>,
}

impl PreparedFont {
    /// Build a minimal subset containing only the characters in `chars` (plus `.notdef`).
    pub fn build(font_bytes: &[u8], chars: impl IntoIterator<Item = char>) -> Result<Self> {
        let face = FontRef::from_index(font_bytes, 0)
            .map_err(|e| PdfError::Font(format!("cannot parse font face: {e}")))?;
        let head = face
            .head()
            .map_err(|e| PdfError::Font(format!("font missing head table: {e}")))?;
        let upem = head.units_per_em().max(1);
        let scale = 1000.0 / f32::from(upem);

        let mut remapper = GlyphRemapper::new();
        remapper.remap(0); // always retain .notdef at GID 0

        let charmap = face.charmap();
        let mut char_to_orig_gid: BTreeMap<char, u16> = BTreeMap::new();
        for ch in chars {
            if ch == '\n' || ch == '\r' || ch == '\t' {
                continue;
            }
            if let Some(gid) = charmap.map(ch) {
                if let Ok(gid_u16) = u16::try_from(gid.to_u32()) {
                    remapper.remap(gid_u16);
                    char_to_orig_gid.insert(ch, gid_u16);
                }
            }
        }

        let subset_bytes = subsetter::subset(font_bytes, 0, &remapper)
            .map_err(|e| PdfError::Font(format!("font subsetting failed: {e:?}")))?;

        let is_cff = subset_bytes.starts_with(b"OTTO");
        let font_stream = if is_cff {
            let raw = FontRef::from_index(&subset_bytes, 0)
                .map_err(|e| PdfError::Font(format!("cannot parse subset OTF: {e}")))?;
            raw.table_data(Tag::new(b"CFF "))
                .ok_or_else(|| PdfError::Font("subset OTF missing CFF table".into()))?
                .as_bytes()
                .to_vec()
        } else {
            subset_bytes
        };

        let mut char_to_cid = HashMap::with_capacity(char_to_orig_gid.len());
        let mut cid_info: BTreeMap<u16, (Option<char>, f32)> = BTreeMap::new();
        cid_info.insert(0, (None, 500.0));

        let glyph_metrics = face.glyph_metrics(Size::unscaled(), LocationRef::default());
        for (ch, orig_gid) in char_to_orig_gid {
            if let Some(new_gid) = remapper.get(orig_gid) {
                char_to_cid.insert(ch, new_gid);
                let adv_units = glyph_metrics
                    .advance_width(GlyphId::new(u32::from(orig_gid)))
                    .map(|a| a * scale)
                    .unwrap_or(if ch.is_ascii() { 500.0 } else { 1000.0 });
                cid_info.entry(new_gid).or_insert((Some(ch), adv_units));
            }
        }

        let (ascent, descent) = face
            .hhea()
            .map(|h| (h.ascender().to_i16(), h.descender().to_i16()))
            .unwrap_or(((upem as i16).saturating_mul(4) / 5, -(upem as i16) / 5));
        let ps_name = face
            .localized_strings(StringId::POSTSCRIPT_NAME)
            .next()
            .map(|s| s.to_string())
            .filter(|s| !s.is_empty() && s.is_ascii())
            .unwrap_or_else(|| "OFDSubsetFont".to_string());

        Ok(Self {
            postscript_name: format!("OFDMGR+{ps_name}"),
            is_cff,
            units_per_em: upem,
            ascent,
            descent,
            bbox: [head.x_min(), head.y_min(), head.x_max(), head.y_max()],
            font_stream,
            char_to_cid,
            cid_info,
        })
    }

    /// Encode `text` into Identity-H 2-byte big-endian CIDs, returning the encoded
    /// bytes and the total advance width in 1000-unit PDF text space.
    pub fn encode_text(&self, text: &str) -> (Vec<u8>, f32) {
        let mut out = Vec::with_capacity(text.len() * 2);
        let mut width_1000 = 0.0_f32;
        for ch in text.chars() {
            if let Some(&cid) = self.char_to_cid.get(&ch) {
                out.extend_from_slice(&cid.to_be_bytes());
                if let Some(&(_, w)) = self.cid_info.get(&cid) {
                    width_1000 += w;
                }
            }
        }
        (out, width_1000)
    }

    /// Measure `text` advance width in points at `font_size_pt`.
    pub fn measure_width_pt(&self, text: &str, font_size_pt: f32) -> f32 {
        let (_, w1000) = self.encode_text(text);
        w1000 * font_size_pt / 1000.0
    }

    /// Write the Type0 font, descendant CIDFont, FontDescriptor, font stream,
    /// and `/ToUnicode` CMap into `pdf`, returning the Type0 font object [`Ref`].
    pub fn write_to_pdf(&self, pdf: &mut Pdf, next_ref: &mut impl FnMut() -> Ref) -> Result<Ref> {
        let type0_id = next_ref();
        let cid_font_id = next_ref();
        let descriptor_id = next_ref();
        let stream_id = next_ref();
        let cmap_id = next_ref();

        let base_name = self.postscript_name.as_bytes();
        let scale = 1000.0 / f32::from(self.units_per_em);

        // 1. Type0 composite font
        pdf.type0_font(type0_id)
            .base_font(Name(base_name))
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid_font_id)
            .to_unicode(cmap_id);

        // 2. Descendant CIDFont
        {
            let mut cid = pdf.cid_font(cid_font_id);
            cid.subtype(if self.is_cff {
                CidFontType::Type0
            } else {
                CidFontType::Type2
            });
            cid.base_font(Name(base_name));
            cid.system_info(SystemInfo {
                registry: Str(b"Adobe"),
                ordering: Str(b"Identity"),
                supplement: 0,
            });
            cid.font_descriptor(descriptor_id);
            cid.default_width(1000.0);
            if !self.is_cff {
                cid.cid_to_gid_map_predefined(Name(b"Identity"));
            }
            let mut widths = cid.widths();
            for (&cid_val, &(_, w)) in &self.cid_info {
                widths.same(cid_val, cid_val, w);
            }
            widths.finish();
        }

        // 3. FontDescriptor
        {
            let mut desc = pdf.font_descriptor(descriptor_id);
            desc.name(Name(base_name));
            desc.flags(FontFlags::SYMBOLIC);
            desc.bbox(Rect::new(
                f32::from(self.bbox[0]) * scale,
                f32::from(self.bbox[1]) * scale,
                f32::from(self.bbox[2]) * scale,
                f32::from(self.bbox[3]) * scale,
            ));
            desc.italic_angle(0.0);
            desc.ascent(f32::from(self.ascent) * scale);
            desc.descent(f32::from(self.descent) * scale);
            desc.cap_height(f32::from(self.ascent) * scale * 0.8);
            desc.stem_v(80.0);
            if self.is_cff {
                desc.font_file3(stream_id);
            } else {
                desc.font_file2(stream_id);
            }
        }

        // 4. Compressed embedded font stream
        let compressed_font = deflate(&self.font_stream)?;
        {
            let mut stream = pdf.stream(stream_id, &compressed_font);
            stream.filter(pdf_writer::Filter::FlateDecode);
            if self.is_cff {
                stream.pair(Name(b"Subtype"), Name(b"CIDFontType0C"));
            } else {
                stream.pair(Name(b"Length1"), self.font_stream.len() as i32);
            }
        }

        // 5. ToUnicode CMap
        let mut cmap = UnicodeCmap::new(
            Name(b"Adobe-Identity-UCS"),
            SystemInfo {
                registry: Str(b"Adobe"),
                ordering: Str(b"UCS"),
                supplement: 0,
            },
        );
        for (&cid_val, &(ch_opt, _)) in &self.cid_info {
            if let Some(ch) = ch_opt {
                cmap.pair(cid_val, ch);
            }
        }
        let compressed_cmap = deflate(&cmap.finish())?;
        pdf.stream(cmap_id, &compressed_cmap)
            .filter(pdf_writer::Filter::FlateDecode);

        Ok(type0_id)
    }
}

pub(crate) fn deflate(data: &[u8]) -> Result<Vec<u8>> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(data)?;
    Ok(encoder.finish()?)
}
