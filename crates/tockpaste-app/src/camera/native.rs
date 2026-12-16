//! Select the native driver at compile time. Capture stays on the camera worker.

#[cfg(target_os = "linux")]
pub(super) use nokhwa_bindings_linux::query;
#[cfg(target_os = "linux")]
pub(super) type Camera = nokhwa_bindings_linux::V4LCaptureDevice<'static>;

#[cfg(target_os = "macos")]
pub(super) use nokhwa_bindings_macos::query_avfoundation as query;
#[cfg(windows)]
pub(super) use nokhwa_bindings_windows::wmf::query_media_foundation_descriptors as query;

#[cfg(any(windows, target_os = "macos"))]
use nokhwa_core::{
    buffer::Buffer,
    error::NokhwaError,
    types::{CameraIndex, RequestedFormat},
};

#[cfg(windows)]
pub(super) struct Camera(nokhwa_bindings_windows::wmf::MediaFoundationDevice);

#[cfg(windows)]
impl Camera {
    pub fn new(index: &CameraIndex, request: RequestedFormat<'_>) -> Result<Self, NokhwaError> {
        let mut device = nokhwa_bindings_windows::wmf::MediaFoundationDevice::new(index.clone())?;
        let format = request
            .fulfill(&device.compatible_format_list()?)
            .ok_or_else(|| NokhwaError::OpenStreamError("No compatible camera format".into()))?;
        device.set_format(format)?;
        device.format_refreshed()?;
        Ok(Self(device))
    }

    pub fn open_stream(&mut self) -> Result<(), NokhwaError> {
        self.0.start_stream()
    }

    pub fn frame(&mut self) -> Result<Buffer, NokhwaError> {
        let format = self.0.format_refreshed()?;
        let (bytes, timestamp) = self.0.raw_bytes()?;
        Ok(Buffer::with_timestamp(
            format.resolution(),
            &bytes,
            format.format(),
            timestamp,
        ))
    }
}

#[cfg(target_os = "macos")]
mod delegate;

#[cfg(target_os = "macos")]
mod av {
    use super::*;
    use delegate::FrameStream;
    use nokhwa_bindings_macos::{
        AVCaptureDevice, AVCaptureDeviceInput, AVCaptureSession, AVCaptureVideoDataOutput,
    };

    pub(crate) struct Camera {
        device: AVCaptureDevice,
        session: AVCaptureSession,
        input: AVCaptureDeviceInput,
        output: AVCaptureVideoDataOutput,
        frames: FrameStream,
    }

    impl Camera {
        pub fn new(index: &CameraIndex, request: RequestedFormat<'_>) -> Result<Self, NokhwaError> {
            let mut device = AVCaptureDevice::new(index)?;
            let format = request
                .fulfill(&device.supported_formats()?)
                .ok_or_else(|| {
                    NokhwaError::OpenStreamError("No compatible camera format".into())
                })?;
            device.set_all(format)?;
            let input = AVCaptureDeviceInput::new(&device)?;
            let session = AVCaptureSession::new();
            let output = AVCaptureVideoDataOutput::new();
            output.set_frame_format(device.active_format()?.format())?;
            session.begin_configuration();
            session.add_input(&input)?;
            session.add_output(&output)?;
            session.commit_configuration();
            let frames = FrameStream::attach(&session)?;
            Ok(Self {
                device,
                session,
                input,
                output,
                frames,
            })
        }

        pub fn open_stream(&mut self) -> Result<(), NokhwaError> {
            self.session.start()
        }

        pub fn frame(&mut self) -> Result<Buffer, NokhwaError> {
            let format = self.device.active_format()?;
            let bytes = self.frames.next()?;
            Ok(Buffer::new(format.resolution(), &bytes, format.format()))
        }
    }

    impl Drop for Camera {
        fn drop(&mut self) {
            self.session.stop();
            self.frames.detach();
            self.session.remove_output(&self.output);
            self.session.remove_input(&self.input);
            self.device.unlock();
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) use av::Camera;
