use std::collections::{BTreeMap, btree_map::Entry};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc,
};

use image::GrayImage;
use tockpaste_core::{Record, SkippedEntry, parse_google_export};
use zeroize::Zeroizing;

use crate::camera::CameraScan;
use crate::locale::Message;
use crate::otp_index::OtpIndex;

#[derive(Default)]
pub struct QrImport {
    pub records: Arc<Vec<Record>>,
    index: OtpIndex,
    blocked: Option<&'static str>,
    pub skipped: Vec<SkippedEntry>,
    pub errors: Vec<Message>,
    pub camera: Option<CameraScan>,
    images: Option<ImageBatch>,
    review_after: Option<u64>,
    batches: BTreeMap<i32, Batch>,
    google_export: bool,
}

struct Batch {
    size: usize,
    seen: BTreeMap<usize, Zeroizing<[u8; 32]>>,
}

type ImageResult = Result<Vec<Zeroizing<String>>, Message>;

struct ImageBatch {
    results: mpsc::Receiver<ImageResult>,
    cancelled: Arc<AtomicBool>,
    finished: usize,
    total: usize,
}

impl ImageBatch {
    fn start(
        paths: Vec<PathBuf>,
        decode: impl Fn(&Path) -> ImageResult + Send + 'static,
    ) -> Result<Self, Message> {
        let total = paths.len();
        let (sender, results) = mpsc::sync_channel(1);
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        std::thread::Builder::new()
            .name("qr-images".into())
            .spawn(move || {
                for path in paths {
                    if stop.load(Ordering::Acquire) || sender.send(decode(&path)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| Message::new("job_start_error"))?;
        Ok(Self {
            results,
            cancelled,
            finished: 0,
            total,
        })
    }
}

impl Drop for ImageBatch {
    fn drop(&mut self) {
        // Dropping the receiver also releases a worker blocked on a full channel.
        self.cancelled.store(true, Ordering::Release);
    }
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

    fn ready(&self) -> bool {
        self.blocked.is_none() && !self.records.is_empty() && self.complete()
    }

    pub fn blocking_error(&self) -> Option<Message> {
        self.blocked.map(Message::new)
    }

    fn block(&mut self, reason: &'static str) -> Message {
        self.blocked = Some(reason);
        self.images = None;
        self.camera = None;
        Message::new(reason)
    }

    pub fn can_submit(&self, frame: u64) -> bool {
        self.camera.is_none()
            && self.images.is_none()
            && self.review_after != Some(frame)
            && self.ready()
    }

    pub fn finish_scan(&mut self, frame: u64) {
        self.camera = None;
        self.review_after = Some(frame);
    }

    pub fn start_images(&mut self, paths: Vec<PathBuf>) -> Result<(), Message> {
        if !paths.is_empty() {
            self.images = Some(ImageBatch::start(paths, decode_qr_image)?);
            self.errors.clear();
        }
        Ok(())
    }

    pub fn image_progress(&self) -> Option<(usize, usize)> {
        self.images
            .as_ref()
            .map(|batch| (batch.finished, batch.total))
    }

    // Apply at most one result per frame. A new draft never shares this receiver.
    pub fn poll_images(&mut self, frame: u64) {
        let Some(batch) = &mut self.images else {
            return;
        };
        let result = match batch.results.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.images = None;
                self.review_after = Some(frame);
                self.errors.push(Message::new("job_interrupted"));
                return;
            }
        };
        batch.finished += 1;
        let index = batch.finished;
        if index == batch.total {
            self.images = None;
            self.review_after = Some(frame);
        }
        if let Err(message) = result.and_then(|codes| self.add_codes(&codes)) {
            self.errors.push(
                Message::new("qr_image_error")
                    .with("index", index.to_string())
                    .with_detail(message),
            );
        }
    }

    pub fn missing_parts(&self) -> impl Iterator<Item = (usize, Vec<usize>)> + '_ {
        self.batches.values().filter_map(|batch| {
            let missing = batch.size - batch.seen.len();
            if missing == 0 {
                return None;
            }
            let examples = (0..batch.size)
                .filter(|index| !batch.seen.contains_key(index))
                .take(8)
                .map(|index| index + 1)
                .collect();
            Some((missing, examples))
        })
    }

    pub fn take_single_standard_record(&mut self) -> Option<Record> {
        if self.images.is_none()
            && self.camera.is_none()
            && !self.google_export
            && self.records.len() == 1
            && self.errors.is_empty()
        {
            self.index = OtpIndex::default();
            return Arc::make_mut(&mut self.records).pop();
        }
        None
    }

    pub fn add_codes(&mut self, codes: &[Zeroizing<String>]) -> Result<(), Message> {
        if let Some(error) = self.blocking_error() {
            return Err(error);
        }
        let mut recognized = false;
        let mut issue = None;
        for code in codes {
            if code.trim_start().starts_with("otpauth-migration://") {
                match self.add_google_export(code) {
                    Ok(()) => recognized = true,
                    Err(message) if self.blocked.is_some() => return Err(message),
                    Err(message) => issue = Some(message),
                }
            } else if let Ok(record) = Record::from_uri(code) {
                self.add_record(record)?;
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
        // Standalone legacy exports may all use the default batch ID of zero.
        if part.size > 1 || part.id != 0 || self.batches.contains_key(&part.id) {
            let batch = self.batches.entry(part.id).or_insert_with(|| Batch {
                size: part.size,
                seen: BTreeMap::new(),
            });
            if batch.size != part.size {
                return Err(self.block("qr_batch_mismatch"));
            }
            match batch.seen.entry(part.index) {
                Entry::Occupied(previous) if previous.get() == &part.fingerprint => return Ok(()),
                Entry::Occupied(_) => return Err(self.block("qr_batch_conflict")),
                Entry::Vacant(slot) => {
                    slot.insert(part.fingerprint);
                }
            }
        }
        self.google_export = true;
        for record in part.records {
            self.add_record(record)?;
        }
        for entry in part.skipped {
            if !self.skipped.contains(&entry) {
                self.skipped.push(entry);
            }
        }
        Ok(())
    }

    fn add_record(&mut self, record: Record) -> Result<(), Message> {
        match self.index.should_append(&self.records, &record) {
            Ok(true) => Arc::make_mut(&mut self.records).push(record),
            Ok(false) => {}
            Err(_) => return Err(self.block("storage_too_large")),
        }
        Ok(())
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
    Ok(QrDecoder::default().decode(image.into_luma8(), false))
}

pub fn decode_qr(image: GrayImage) -> Vec<Zeroizing<String>> {
    let mut prepared = rqrr::PreparedImage::prepare(image);
    prepared
        .detect_grids()
        .into_iter()
        .filter_map(|grid| grid.decode().ok().map(|(_, text)| Zeroizing::new(text)))
        .collect()
}

#[derive(Default)]
pub(crate) struct QrDecoder {
    quirc: quircs::Quirc,
    scratch: GrayImage,
}

impl QrDecoder {
    pub fn decode_camera(&mut self, image: GrayImage) -> Vec<Zeroizing<String>> {
        self.decode(image, true)
    }

    fn decode(&mut self, image: GrayImage, camera: bool) -> Vec<Zeroizing<String>> {
        let (width, height) = image.dimensions();
        if width.min(height) < 21 {
            return Vec::new();
        }
        // Run the read-only decoder first. rqrr takes ownership and overwrites its input.
        let codes = decode_with_quirc(&mut self.quirc, &image);
        if !codes.is_empty() {
            return codes;
        }
        if self.scratch.dimensions() != image.dimensions() {
            self.scratch = GrayImage::new(width, height);
        }
        local_contrast(&image, &mut self.scratch);
        let codes = decode_with_quirc(&mut self.quirc, &self.scratch);
        if !codes.is_empty() {
            return codes;
        }
        if camera {
            for kernel in [
                [0., -2., 0., -2., 9., -2., 0., -2., 0.],
                [0., -1., 0., -1., 5., -1., 0., -1., 0.],
            ] {
                let codes = decode_qr(image::imageops::filter3x3(&image, &kernel));
                if !codes.is_empty() {
                    return codes;
                }
            }
        }
        decode_qr(image)
    }
}

fn decode_with_quirc(decoder: &mut quircs::Quirc, image: &GrayImage) -> Vec<Zeroizing<String>> {
    decoder
        .identify(
            image.width() as usize,
            image.height() as usize,
            image.as_raw(),
        )
        .flatten()
        .filter_map(|code| {
            let bytes = code.decode().ok()?.payload;
            match String::from_utf8(bytes) {
                Ok(text) => Some(Zeroizing::new(text)),
                Err(error) => {
                    drop(Zeroizing::new(error.into_bytes()));
                    None
                }
            }
        })
        .collect()
}

// Enhance module boundaries on defocused images without amplifying a uniform
// background. Four pixels span the narrow modules in small camera previews.
fn local_contrast(image: &GrayImage, output: &mut GrayImage) {
    const RADIUS: usize = 4;
    let width = image.width() as usize;
    let height = image.height() as usize;
    let pixels = image.as_raw();
    let output = output.as_mut();
    let vertical = RADIUS * width;
    let bottom = (height - RADIUS) * width;
    output[..vertical].copy_from_slice(&pixels[..vertical]);
    output[bottom..].copy_from_slice(&pixels[bottom..]);
    for row in (vertical..bottom).step_by(width) {
        let end = row + width;
        output[row..row + RADIUS].copy_from_slice(&pixels[row..row + RADIUS]);
        output[end - RADIUS..end].copy_from_slice(&pixels[end - RADIUS..end]);
        for i in row + RADIUS..end - RADIUS {
            let neighbors = i16::from(pixels[i - RADIUS])
                + i16::from(pixels[i + RADIUS])
                + i16::from(pixels[i - vertical])
                + i16::from(pixels[i + vertical]);
            let detail = 4 * i16::from(pixels[i]) - neighbors;
            output[i] = (128 + 3 * detail).clamp(0, 255) as u8;
        }
    }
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
    fn image_worker_preserves_order_errors_and_the_review_frame() {
        let caller = std::thread::current().id();
        let mut import = QrImport::default();
        let paths = ["second", "bad", "first"].map(PathBuf::from).to_vec();
        import.images = Some(
            ImageBatch::start(paths, move |path| {
                assert_ne!(caller, std::thread::current().id());
                match path.to_str().unwrap() {
                    "second" => Ok(vec![Zeroizing::new(GOOGLE_PART_2.into())]),
                    "first" => Ok(vec![Zeroizing::new(GOOGLE_PART_1.into())]),
                    _ => Err(Message::new("qr_image_read_error")),
                }
            })
            .unwrap(),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while import.image_progress().is_some() {
            assert!(std::time::Instant::now() < deadline);
            assert!(!import.can_submit(7));
            import.poll_images(7);
            std::thread::yield_now();
        }
        assert_eq!(import.records.len(), 2);
        assert_eq!(import.records[0].service(), "Literal");
        assert_eq!(import.records[1].service(), "Acme");
        assert_eq!(
            import.errors,
            [Message::new("qr_image_error")
                .with("index", 2.to_string())
                .with_detail(Message::new("qr_image_read_error"))]
        );
        assert!(!import.can_submit(7));
        assert!(import.can_submit(8));
    }

    #[test]
    fn image_batch_waits_for_all_files_before_offering_single_preview() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("entry.png");
        image_for("otpauth://totp/Example:test?secret=JBSWY3DPEHPK3PXP")
            .save(&path)
            .unwrap();
        let mut import = QrImport::default();
        import.start_images(vec![path.clone(), path]).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while import.image_progress().is_some() {
            assert!(std::time::Instant::now() < deadline);
            assert!(import.take_single_standard_record().is_none());
            import.poll_images(3);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(import.errors.is_empty());
        assert_eq!(
            import.take_single_standard_record().unwrap().account(),
            "test"
        );
    }

    #[test]
    fn dropping_a_draft_stops_the_batch_and_discards_the_in_flight_result() {
        let (started, calls) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        let batch = ImageBatch::start(vec!["first".into(), "second".into()], move |path| {
            started.send(path.to_owned()).unwrap();
            paused.recv().unwrap();
            Ok(Vec::new())
        })
        .unwrap();
        let timeout = std::time::Duration::from_secs(5);
        assert_eq!(calls.recv_timeout(timeout).unwrap(), Path::new("first"));
        drop(batch);
        resume.send(()).unwrap();
        assert_eq!(
            calls.recv_timeout(timeout),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn camera_reuses_contrast_buffer_and_refreshes_edges_on_resize() {
        let mut decoder = QrDecoder::default();
        let blank = |width, value| GrayImage::from_pixel(width, 48, Luma([value]));
        assert!(decoder.decode_camera(blank(64, 30)).is_empty());
        let buffer = decoder.scratch.as_ptr();
        assert!(decoder.decode_camera(blank(64, 80)).is_empty());
        assert_eq!(buffer, decoder.scratch.as_ptr());
        assert_eq!(decoder.scratch.get_pixel(63, 24)[0], 80);
        assert_eq!(decoder.scratch.get_pixel(32, 24)[0], 128);
        assert!(decoder.decode_camera(blank(72, 90)).is_empty());
        assert_eq!(decoder.scratch.dimensions(), (72, 48));
        assert_eq!(decoder.scratch.get_pixel(71, 47)[0], 90);
        assert_eq!(
            decoder.decode_camera(image_for(GOOGLE_PART_1))[0].as_str(),
            GOOGLE_PART_1
        );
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
            import
                .add_codes(&QrDecoder::default().decode_camera(frame))
                .unwrap();
            assert_eq!(import.records[0].code_at(59).as_str(), "46119246");
        }
    }

    #[test]
    fn fallback_reads_google_exports_and_blurred_files() {
        let mut decoder = quircs::Quirc::default();
        let codes = decode_with_quirc(&mut decoder, &image_for(GOOGLE_PART_1));
        assert_eq!(codes[0].as_str(), GOOGLE_PART_1);
        for (text, size, sigma) in [(GOOGLE_PART_1, 3, 1.4), (GOOGLE_PART_2, 5, 2.6)] {
            let qr = QrCode::new(text.as_bytes())
                .unwrap()
                .render::<Luma<u8>>()
                .module_dimensions(size, size)
                .build();
            let mut scene = GrayImage::from_pixel(640, 480, Luma([60]));
            image::imageops::replace(&mut scene, &qr, 83, 71);
            let image = image::imageops::blur(&scene, sigma);
            assert!(
                QrDecoder::default()
                    .decode(image, false)
                    .iter()
                    .any(|code| code.as_str() == text)
            );
        }
        assert!(
            QrDecoder::default()
                .decode(GrayImage::new(1, 1), false)
                .is_empty()
        );
    }

    #[test]
    fn repeated_part_must_match_decoded_content_even_after_completion() {
        let mut import = QrImport::default();
        let first = Zeroizing::new(GOOGLE_PART_1.to_owned());
        let second = Zeroizing::new(GOOGLE_PART_2.to_owned());
        import.add_codes(std::slice::from_ref(&first)).unwrap();
        let equivalent = Zeroizing::new(GOOGLE_PART_1.replace("data=C", "data=%43"));
        import.add_codes(&[equivalent]).unwrap();
        assert_eq!(import.records.len(), 1);
        import.add_codes(std::slice::from_ref(&second)).unwrap();
        assert!(import.can_submit(1));
        let conflicting = Zeroizing::new(GOOGLE_PART_1.replacen("IDEy", "IDQy", 1));
        assert_eq!(
            import.add_codes(&[conflicting]),
            Err(Message::new("qr_batch_conflict"))
        );
        assert!(!import.can_submit(2));
        assert_eq!(import.records.len(), 2);
        assert!(import.add_codes(&[second, first]).is_err());
        assert!(!import.can_submit(3));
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
