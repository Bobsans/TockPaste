use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use image::GrayImage;
use rxing::common::HybridBinarizer;
use rxing::qrcode::cpp_port::QrReader;
use rxing::{BarcodeFormat, BinaryBitmap, DecodeHints, Luma8Source, Reader};
use tockpaste_core::{Record, SkippedEntry, parse_google_export};
use zeroize::Zeroizing;

use crate::camera::CameraScan;
use crate::locale::Message;

#[derive(Default)]
pub struct QrImport {
    pub records: Vec<Record>,
    pub skipped: Vec<SkippedEntry>,
    pub errors: Vec<Message>,
    pub camera: Option<CameraScan>,
    batches: BTreeMap<i32, Batch>,
    google_export: bool,
}

struct Batch {
    size: usize,
    seen: BTreeSet<usize>,
}

impl QrImport {
    pub fn has_results(&self) -> bool {
        self.google_export || !self.records.is_empty()
    }

    fn complete(&self) -> bool {
        self.batches
            .values()
            .all(|batch| batch.seen.len() == batch.size)
    }

    pub fn ready(&self) -> bool {
        !self.records.is_empty() && self.complete()
    }

    pub fn missing_parts(&self) -> impl Iterator<Item = (usize, Vec<usize>)> + '_ {
        self.batches.values().filter_map(|batch| {
            let missing = batch.size - batch.seen.len();
            if missing == 0 {
                return None;
            }
            let examples = (0..batch.size)
                .filter(|index| !batch.seen.contains(index))
                .take(8)
                .map(|index| index + 1)
                .collect();
            Some((missing, examples))
        })
    }

    pub fn take_single_standard_record(&mut self) -> Option<Record> {
        if !self.google_export && self.records.len() == 1 && self.errors.is_empty() {
            return self.records.pop();
        }
        None
    }

    pub fn add_codes(&mut self, codes: &[Zeroizing<String>]) -> Result<(), Message> {
        let mut recognized = false;
        let mut issue = None;
        for code in codes {
            if code.trim_start().starts_with("otpauth-migration://") {
                match self.add_google_export(code) {
                    Ok(()) => recognized = true,
                    Err(message) => issue = Some(message),
                }
            } else if let Ok(record) = Record::from_uri(code) {
                self.add_record(record);
                recognized = true;
            } else if code.trim_start().starts_with("otpauth://") {
                issue.get_or_insert_with(|| Message::new("qr_otp_unsupported"));
            }
        }
        match issue {
            Some(message) => Err(message),
            None if recognized => Ok(()),
            None => Err(Message::new("qr_not_found")),
        }
    }

    pub fn add_camera_codes(&mut self, codes: &[Zeroizing<String>]) -> bool {
        if codes.is_empty() {
            return false;
        }
        let was_ready = self.ready();
        let record_count = self.records.len();
        self.errors.clear();
        match self.add_codes(codes) {
            Ok(()) => self.ready() && (!was_ready || self.records.len() > record_count),
            Err(message) => {
                self.errors.push(message);
                false
            }
        }
    }

    fn add_google_export(&mut self, code: &str) -> Result<(), Message> {
        let part = parse_google_export(code)?;
        if part.size > 1 || self.batches.contains_key(&part.id) {
            let batch = self.batches.entry(part.id).or_insert_with(|| Batch {
                size: part.size,
                seen: BTreeSet::new(),
            });
            if batch.size != part.size {
                return Err(Message::new("qr_batch_mismatch"));
            }
            if !batch.seen.insert(part.index) {
                return Ok(());
            }
        }
        self.google_export = true;
        for record in part.records {
            self.add_record(record);
        }
        for entry in part.skipped {
            if !self.skipped.contains(&entry) {
                self.skipped.push(entry);
            }
        }
        Ok(())
    }

    fn add_record(&mut self, record: Record) {
        if !self
            .records
            .iter()
            .any(|existing| existing.same_otp(&record))
        {
            self.records.push(record);
        }
    }
}

pub fn decode_qr_image(path: &Path) -> Result<Vec<Zeroizing<String>>, Message> {
    let mut reader = image::ImageReader::open(path)
        .map_err(|_| Message::new("qr_image_open_error"))?
        .with_guessed_format()
        .map_err(|_| Message::new("qr_image_format_error"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|_| Message::new("qr_image_read_error"))?;
    Ok(decode_qr_with_fallback(&image.into_luma8()))
}

pub fn decode_qr(image: GrayImage) -> Vec<Zeroizing<String>> {
    let mut prepared = rqrr::PreparedImage::prepare(image);
    prepared
        .detect_grids()
        .into_iter()
        .filter_map(|grid| grid.decode().ok().map(|(_, text)| Zeroizing::new(text)))
        .collect()
}

pub fn decode_camera_qr(image: GrayImage) -> Vec<Zeroizing<String>> {
    let codes = decode_qr_with_fallback(&image);
    if !codes.is_empty() {
        return codes;
    }

    for kernel in [
        [0., -2., 0., -2., 9., -2., 0., -2., 0.],
        [0., -1., 0., -1., 5., -1., 0., -1., 0.],
    ] {
        let sharpened = image::imageops::filter3x3(&image, &kernel);
        let codes = decode_qr(sharpened);
        if !codes.is_empty() {
            return codes;
        }
    }
    Vec::new()
}

fn decode_qr_with_fallback(image: &GrayImage) -> Vec<Zeroizing<String>> {
    let codes = decode_qr(image.clone());
    if codes.is_empty() {
        return decode_qr_with_zxing(image).into_iter().collect();
    }
    codes
}

fn decode_qr_with_zxing(image: &GrayImage) -> Option<Zeroizing<String>> {
    let source = Luma8Source::new_with_slice(image.as_raw(), image.width(), image.height()).ok()?;
    let mut bitmap = BinaryBitmap::new(HybridBinarizer::new(source));
    let hints = DecodeHints {
        TryHarder: Some(true),
        PossibleFormats: Some([BarcodeFormat::QR_CODE].into_iter().collect()),
        ..Default::default()
    };
    let result = QrReader::default()
        .decode_with_hints(&mut bitmap, &hints)
        .ok()?;
    Some(Zeroizing::new(result.getText().to_owned()))
}

#[cfg(test)]
mod tests {
    use image::Luma;
    use qrcode::QrCode;

    use super::*;

    const GOOGLE_PART_1: &str = concat!(
        "otpauth-migration://offline?data=",
        "CkcKIDEyMzQ1Njc4OTAxMjM0NTY3ODkwMTIzNDU2Nzg5MDEyEhdBY21lOmFsaWNlQGV4YW1wbGUudGVzdBoEQWNtZSACKAIwAgo0",
        "ChQxMjM0NTY3ODkwMTIzNDU2Nzg5MBINRXhhbXBsZTp0b2tlbhoHRXhhbXBsZSABKAEwARACGAIgACgq"
    );
    const GOOGLE_PART_2: &str = concat!(
        "otpauth-migration://offline?data=",
        "Ci8KEvv6%2F%2Fv6%2F%2Fv6%2F%2Fv6%2F%2Fv6%2F%2Fv6%2FxIKYWxpY2U6dGVhbRoHTGl0ZXJhbCABKAEwAhACGAIgASgq"
    );

    fn image_for(code: &str) -> GrayImage {
        QrCode::new(code.as_bytes())
            .unwrap()
            .render::<Luma<u8>>()
            .min_dimensions(350, 350)
            .build()
    }

    #[test]
    fn camera_recovers_blurred_google_export_qr() {
        use image::imageops;

        for (module_size, sigma) in [(2, 1.0), (4, 1.4)] {
            let qr = QrCode::new(GOOGLE_PART_1.as_bytes())
                .unwrap()
                .render::<Luma<u8>>()
                .module_dimensions(module_size, module_size)
                .build();
            let mut scene = GrayImage::from_pixel(640, 480, Luma([60]));
            imageops::replace(&mut scene, &qr, 83, 71);
            let frame = imageops::blur(&scene, sigma);
            assert!(decode_qr(frame.clone()).is_empty());

            let mut import = QrImport::default();
            import.add_codes(&decode_camera_qr(frame)).unwrap();
            assert_eq!(import.records[0].code_at(59).as_str(), "46119246");
        }
    }

    #[test]
    fn zxing_reads_a_google_export_qr() {
        let code = decode_qr_with_zxing(&image_for(GOOGLE_PART_1)).unwrap();
        assert_eq!(code.as_str(), GOOGLE_PART_1);
    }

    #[test]
    fn joins_google_v2_qr_parts_from_a_frame_and_a_file() {
        let camera_codes = decode_qr(image_for(GOOGLE_PART_2));
        let mut import = QrImport::default();
        import.add_codes(&camera_codes).unwrap();
        import.add_codes(&camera_codes).unwrap();
        assert_eq!(import.missing_parts().collect::<Vec<_>>(), [(1, vec![1])]);
        assert!(!import.ready());
        assert_eq!(import.records.len(), 1);
        assert_eq!(import.records[0].service(), "Literal");
        assert_eq!(import.records[0].account(), "alice:team");

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("synthetic-export.png");
        image_for(GOOGLE_PART_1).save(&path).unwrap();
        import.add_codes(&decode_qr_image(&path).unwrap()).unwrap();

        assert!(import.ready());
        assert_eq!(import.records.len(), 2);
        let acme = &import.records[1];
        assert_eq!(acme.service(), "Acme");
        assert_eq!(acme.account(), "alice@example.test");
        assert_eq!(acme.code_at(59).as_str(), "46119246");
        assert_eq!(import.skipped[0].name, "Example:token");
        assert_eq!(import.skipped[0].reason, tockpaste_core::SkipReason::Hotp);
        assert!(import.take_single_standard_record().is_none());
    }

    #[test]
    fn ordinary_qr_retains_the_editable_single_record_preview() {
        let code = "otpauth://totp/Example:alice?secret=JBSWY3DPEHPK3PXP";
        let mut import = QrImport::default();
        import.add_codes(&decode_qr(image_for(code))).unwrap();
        let record = import.take_single_standard_record().unwrap();
        assert_eq!(record.account(), "alice");
        assert_eq!(record.service(), "Example");
    }

    #[test]
    fn malformed_google_qr_cannot_be_saved() {
        let codes = decode_qr(image_for("otpauth-migration://offline?data=AAAA"));
        let mut import = QrImport::default();
        assert!(import.add_codes(&codes).is_err());
        assert!(!import.has_results());
        assert!(!import.ready());
    }

    #[test]
    fn camera_keeps_scanning_after_a_google_export_without_totp() {
        let hotp_only = Zeroizing::new(
            concat!(
                "otpauth-migration://offline?data=",
                "CjQKFDEyMzQ1Njc4OTAxMjM0NTY3ODkwEg1FeGFtcGxlOnRva2VuGgdFeGFtcGxlIAEoATABEAIYAQ"
            )
            .into(),
        );
        let mut import = QrImport::default();
        assert!(!import.add_camera_codes(std::slice::from_ref(&hotp_only)));
        assert_eq!(import.skipped[0].reason, tockpaste_core::SkipReason::Hotp);
        assert!(import.errors.is_empty());

        assert!(!import.add_camera_codes(&[Zeroizing::new(GOOGLE_PART_1.into())]));
        assert!(import.add_camera_codes(&[Zeroizing::new(GOOGLE_PART_2.into())]));
        assert_eq!(import.records.len(), 2);
        assert!(!import.add_camera_codes(&[hotp_only]));
    }
}
