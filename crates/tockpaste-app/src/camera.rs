use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui;
use zeroize::Zeroizing;

use crate::locale::Message;

pub const AVAILABLE: bool = cfg!(any(windows, target_os = "macos", target_os = "linux"));

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StreamId {
    device: usize,
    generation: u64,
}

struct Frame {
    stream: StreamId,
    image: egui::ColorImage,
    codes: Vec<Zeroizing<String>>,
}

enum Event {
    Devices(Vec<String>),
    Error(Option<StreamId>, Message),
}

pub struct CameraScan {
    select: Sender<StreamId>,
    events: Receiver<Event>,
    frames: Receiver<Frame>,
    pub devices: Vec<String>,
    stream: StreamId,
    pub preview: Option<egui::TextureHandle>,
    pub error: Option<Message>,
}

impl CameraScan {
    #[cfg(test)]
    pub(crate) fn simulated() -> Self {
        Self {
            select: mpsc::channel().0,
            events: mpsc::channel().1,
            frames: mpsc::channel().1,
            devices: Vec::new(),
            stream: StreamId::default(),
            preview: None,
            error: None,
        }
    }

    pub fn start(ctx: &egui::Context) -> Result<Self, Message> {
        let (select, selections) = mpsc::channel();
        let (events_tx, events) = mpsc::channel();
        let (frames_tx, frames) = mpsc::sync_channel(1);
        let viewport = ctx.viewport_id();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("qr-camera".into())
            .spawn(move || backend::run(&selections, &events_tx, &frames_tx, &ctx, viewport))
            .map_err(|_| Message::new("camera_start_error"))?;
        Ok(Self {
            select,
            events,
            frames,
            devices: Vec::new(),
            stream: StreamId::default(),
            preview: None,
            error: None,
        })
    }

    pub fn selected(&self) -> usize {
        self.stream.device
    }

    pub fn switch(&mut self, device: usize) {
        // A pending frame or error may outlive a round trip to another device.
        let next = StreamId {
            device,
            generation: self.stream.generation.wrapping_add(1),
        };
        let _ = self.frames.try_recv();
        if self.select.send(next).is_ok() {
            self.stream = next;
            self.preview = None;
            self.error = None;
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<Zeroizing<String>> {
        for event in self.events.try_iter() {
            match event {
                Event::Devices(devices) => self.devices = devices,
                Event::Error(stream, message)
                    if stream.is_none_or(|stream| stream == self.stream) =>
                {
                    self.error = Some(message);
                    self.preview = None;
                }
                Event::Error(..) => {}
            }
        }
        if self.error.is_some() {
            return Vec::new();
        }
        let Ok(frame) = self.frames.try_recv() else {
            return Vec::new();
        };
        if frame.stream != self.stream {
            return Vec::new();
        }
        if let Some(texture) = self.preview.as_mut() {
            texture.set(frame.image, egui::TextureOptions::LINEAR);
        } else {
            self.preview =
                Some(ctx.load_texture("qr-camera", frame.image, egui::TextureOptions::LINEAR));
        }
        frame.codes
    }
}

#[test]
fn returning_to_a_camera_discards_old_frames_and_errors() {
    let ctx = egui::Context::default();
    let (select, requests) = mpsc::channel();
    let (events, rx) = mpsc::channel();
    let (frames, fr) = mpsc::sync_channel(1);
    let mut scan = CameraScan {
        select,
        events: rx,
        frames: fr,
        devices: vec!["A".into(), "B".into()],
        ..CameraScan::simulated()
    };
    let frame = |stream| Frame {
        stream,
        image: egui::ColorImage::from_rgb([1, 1], &[0; 3]),
        codes: vec![Zeroizing::new("fresh".into())],
    };
    let old = scan.stream;
    scan.switch(1);
    scan.switch(0);
    assert_eq!(requests.try_recv().unwrap().device, 1);
    let current = requests.try_recv().unwrap();
    assert_eq!(old.device, current.device);
    assert_ne!(old.generation, current.generation);
    let error = |id| Event::Error(Some(id), Message::new("camera_frame_lost"));
    events.send(error(old)).unwrap();
    frames.try_send(frame(old)).unwrap();
    assert!(scan.poll(&ctx).is_empty());
    assert!(scan.error.is_none() && scan.preview.is_none());
    frames.try_send(frame(current)).unwrap();
    assert_eq!(scan.poll(&ctx)[0].as_str(), "fresh");
    assert!(scan.preview.is_some());
    frames.try_send(frame(current)).unwrap();
    events.send(error(current)).unwrap();
    assert!(scan.poll(&ctx).is_empty());
    assert!(scan.error.is_some() && scan.preview.is_none());
}

#[test]
fn import_is_frozen_until_the_final_camera_result_has_been_shown() {
    let mut import = crate::qr_import::QrImport::default();
    let code = |account| {
        Zeroizing::new(format!(
            "otpauth://totp/Example:{account}?secret=JBSWY3DPEHPK3PXP"
        ))
    };
    import.add_codes(&[code("first")]).unwrap();
    assert!(import.can_submit(1));
    import.camera = Some(CameraScan::simulated());
    assert!(!import.can_submit(2));
    assert!(import.take_single_standard_record().is_none());
    assert!(import.add_camera_codes(&[code("second")]));
    import.finish_scan(2);
    assert!(!import.can_submit(2));
    assert!(import.can_submit(3));
    assert_eq!(import.records.len(), 2);
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod native;

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod backend {
    use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError};
    use std::time::{Duration, Instant};

    use super::native::{Camera, query};
    use eframe::egui;
    use image::imageops::FilterType;
    use image::{DynamicImage, ImageFormat};
    use nokhwa_core::buffer::Buffer;
    use nokhwa_core::pixel_format::RgbFormat;
    #[cfg(target_os = "linux")]
    use nokhwa_core::traits::CaptureBackendTrait;
    use nokhwa_core::types::{
        CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType,
    };
    use sha2::{Digest, Sha256};
    use zeroize::Zeroizing;

    use super::{Event, Frame, Message, StreamId};
    use crate::qr_import::QrDecoder;

    pub fn run(
        selections: &Receiver<StreamId>,
        events: &Sender<Event>,
        frames: &SyncSender<Frame>,
        ctx: &egui::Context,
        viewport: egui::ViewportId,
    ) {
        let send = |event| {
            let _ = events.send(event);
            ctx.request_repaint_of(viewport);
        };
        #[cfg(target_os = "macos")]
        if let Err(message) = request_access(selections) {
            send(Event::Error(None, message));
            return;
        }
        let devices = match query() {
            Ok(devices) if !devices.is_empty() => devices,
            Ok(_) => {
                send(Event::Error(None, Message::new("camera_missing")));
                return;
            }
            Err(_) => {
                send(Event::Error(None, Message::new("camera_list_error")));
                return;
            }
        };
        send(Event::Devices(
            devices.iter().map(|device| device.human_name()).collect(),
        ));
        let mut selected = StreamId::default();
        while let Some(device) = devices.get(selected.device) {
            match capture(selected, device.index(), selections, frames, ctx, viewport) {
                Ok(Some(next)) => selected = next,
                Ok(None) => break,
                Err(message) => {
                    send(Event::Error(Some(selected), message));
                    match selections.recv() {
                        Ok(next) => selected = next,
                        Err(_) => break,
                    }
                }
            }
        }
    }

    #[cfg(target_os = "macos")]
    fn request_access(selections: &Receiver<StreamId>) -> Result<(), Message> {
        use std::sync::mpsc;
        let (permission, result) = mpsc::channel();
        nokhwa_bindings_macos::request_permission_with_callback(move |granted| {
            let _ = permission.send(granted);
        });
        loop {
            match result.recv_timeout(Duration::from_millis(100)) {
                Ok(true) => return Ok(()),
                Ok(false) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(Message::new("camera_macos_permission"));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if selections.try_recv() == Err(TryRecvError::Disconnected) {
                        return Err(Message::new("camera_cancelled"));
                    }
                }
            }
        }
    }

    fn open_camera(index: &CameraIndex) -> Result<Camera, Message> {
        let preferred = [
            FrameFormat::MJPEG,
            FrameFormat::YUYV,
            FrameFormat::NV12,
            FrameFormat::RAWRGB,
        ];
        let mut camera = preferred
            .into_iter()
            .find_map(|format| {
                let format = CameraFormat::new_from(1920, 1080, format, 30);
                Camera::new(
                    index,
                    RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(format)),
                )
                .ok()
            })
            .or_else(|| {
                Camera::new(
                    index,
                    RequestedFormat::new::<RgbFormat>(RequestedFormatType::None),
                )
                .ok()
            })
            .ok_or(Message::new("camera_open_error"))?;
        camera
            .open_stream()
            .map_err(|_| Message::new("camera_enable_error"))?;
        Ok(camera)
    }

    type CodeFingerprint = Zeroizing<[u8; 32]>;

    fn submit_frame(
        frames: &SyncSender<Frame>,
        mut frame: Frame,
        previous: &mut Vec<CodeFingerprint>,
    ) -> bool {
        let mut current = Vec::with_capacity(frame.codes.len());
        frame.codes.retain(|code| {
            let fingerprint = Zeroizing::new(Sha256::digest(code.as_bytes()).into());
            let fresh = !previous.contains(&fingerprint);
            current.push(fingerprint);
            fresh
        });
        // A dropped frame must not suppress a code the UI has never received.
        if frames.try_send(frame).is_err() {
            return false;
        }
        *previous = current;
        true
    }

    fn capture(
        stream: StreamId,
        index: &CameraIndex,
        selections: &Receiver<StreamId>,
        frames: &SyncSender<Frame>,
        ctx: &egui::Context,
        viewport: egui::ViewportId,
    ) -> Result<Option<StreamId>, Message> {
        let mut camera = open_camera(index)?;
        let mut decoder = QrDecoder::default();
        let mut next_frame = Instant::now();
        let mut received_frame = false;
        let mut last_codes = Vec::new();
        loop {
            match selections.try_recv() {
                Ok(next) => return Ok(Some(next)),
                Err(TryRecvError::Disconnected) => return Ok(None),
                Err(TryRecvError::Empty) => {}
            }
            let frame = camera.frame().map_err(|_| {
                Message::new(if received_frame {
                    "camera_frame_lost"
                } else {
                    "camera_open_error"
                })
            })?;
            if frame.buffer().is_empty() || Instant::now() < next_frame {
                continue;
            }
            next_frame = Instant::now() + Duration::from_millis(100);
            let image = decode_frame(&frame).ok_or(Message::new("camera_format_error"))?;
            received_frame = true;
            let codes = decoder.decode_camera(image.to_luma8());
            let pixels_per_point = ctx.input_for(viewport, |input| input.pixels_per_point());
            let preview_limit = (640.0 * pixels_per_point).ceil().clamp(640.0, 1280.0) as u32;
            let image = if image.width().max(image.height()) > preview_limit {
                image.resize(preview_limit, preview_limit, FilterType::Triangle)
            } else {
                image
            };
            let rgb = image.into_rgb8();
            let size = [rgb.width() as usize, rgb.height() as usize];
            let frame = Frame {
                stream,
                image: egui::ColorImage::from_rgb(size, rgb.as_raw()),
                codes,
            };
            if submit_frame(frames, frame, &mut last_codes) {
                ctx.request_repaint_of(viewport);
            }
        }
    }

    fn decode_frame(frame: &Buffer) -> Option<DynamicImage> {
        if frame.source_frame_format() == FrameFormat::MJPEG {
            return image::load_from_memory_with_format(frame.buffer(), ImageFormat::Jpeg).ok();
        }
        frame
            .decode_image::<RgbFormat>()
            .ok()
            .map(DynamicImage::ImageRgb8)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn camera_moves_new_codes_and_retries_dropped_frames() {
            let (sender, receiver) = std::sync::mpsc::sync_channel(1);
            let mut previous = Vec::new();
            let frame = |text: &str| Frame {
                stream: StreamId::default(),
                image: egui::ColorImage::from_rgb([1, 1], &[0, 0, 0]),
                codes: vec![Zeroizing::new(text.to_owned())],
            };
            let first = frame("first");
            let allocation = first.codes[0].as_ptr();
            assert!(submit_frame(&sender, first, &mut previous));
            assert!(!submit_frame(&sender, frame("second"), &mut previous));
            let received = receiver.recv().unwrap();
            assert_eq!(received.codes[0].as_ptr(), allocation);
            assert!(submit_frame(&sender, frame("second"), &mut previous));
            assert_eq!(receiver.recv().unwrap().codes[0].as_str(), "second");
            assert!(submit_frame(&sender, frame("second"), &mut previous));
            assert!(receiver.recv().unwrap().codes.is_empty());
            let mut blank = frame("unused");
            blank.codes.clear();
            assert!(submit_frame(&sender, blank, &mut previous));
            assert!(receiver.recv().unwrap().codes.is_empty());
            assert!(submit_frame(&sender, frame("second"), &mut previous));
            assert_eq!(receiver.recv().unwrap().codes[0].as_str(), "second");
        }

        #[test]
        fn reads_qr_from_a_compressed_webcam_frame() {
            let uri = "otpauth://totp/Example:alice?secret=JBSWY3DPEHPK3PXP";
            let image = qrcode::QrCode::new(uri.as_bytes())
                .unwrap()
                .render::<image::Luma<u8>>()
                .min_dimensions(320, 320)
                .build();
            let mut jpeg = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
                .encode_image(&image)
                .unwrap();
            let frame = Buffer::new(
                nokhwa_core::types::Resolution::new(image.width(), image.height()),
                &jpeg,
                FrameFormat::MJPEG,
            );
            let codes =
                QrDecoder::default().decode_camera(decode_frame(&frame).unwrap().into_luma8());
            assert_eq!(codes.len(), 1);
            assert_eq!(codes[0].as_str(), uri);
        }

        #[test]
        #[ignore = "opens a physical camera and decodes one frame in memory"]
        fn physical_camera_frame() {
            #[cfg(target_os = "macos")]
            {
                let (_tx, rx) = std::sync::mpsc::channel();
                request_access(&rx).unwrap();
            }
            let devices = query().expect("camera enumeration");
            println!("Detected {} video devices", devices.len());
            let id = std::env::var("TOCKPASTE_CAMERA_INDEX")
                .map(|value| value.parse::<usize>().expect("invalid camera index"))
                .unwrap_or(0);
            let device = devices.get(id).expect("camera index unavailable");
            let mut camera = open_camera(device.index()).unwrap();
            let frame = camera.frame().expect("camera frame");
            let image = decode_frame(&frame).expect("camera image");
            assert!(image.width() > 0 && image.height() > 0);
            println!(
                "Device {id} decoded {} x {} frame in memory",
                image.width(),
                image.height()
            );
        }
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod backend {
    use std::sync::mpsc::{Receiver, Sender, SyncSender};

    use eframe::egui;

    use super::{Event, Frame, Message, StreamId};

    pub fn run(
        _: &Receiver<StreamId>,
        events: &Sender<Event>,
        _: &SyncSender<Frame>,
        ctx: &egui::Context,
        viewport: egui::ViewportId,
    ) {
        let _ = events.send(Event::Error(None, Message::new("camera_not_supported")));
        ctx.request_repaint_of(viewport);
    }
}
