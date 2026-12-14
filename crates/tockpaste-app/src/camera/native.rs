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
mod av {
    use super::*;
    use nokhwa_bindings_macos::{
        AVCaptureDevice, AVCaptureDeviceInput, AVCaptureSession, AVCaptureVideoCallback,
        AVCaptureVideoDataOutput,
    };
    use nokhwa_core::types::FrameFormat;
    use std::{ffi::c_void, sync::Arc, time::Duration};

    type Sample = (Vec<u8>, FrameFormat, Option<Duration>);

    pub(crate) struct Camera {
        device: AVCaptureDevice,
        session: AVCaptureSession,
        input: AVCaptureDeviceInput,
        output: AVCaptureVideoDataOutput,
        callback: AVCaptureVideoCallback,
        // The delegate borrows this allocation through a raw pointer.
        _sender: Arc<flume::Sender<Sample>>,
        frames: flume::Receiver<Sample>,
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
            let (sender, frames) = flume::unbounded();
            let sender = Arc::new(sender);
            let callback = AVCaptureVideoCallback::new(c"TockPaste.camera", &sender)?;
            output.set_frame_format(device.active_format()?.format())?;
            output.add_delegate(&callback)?;
            session.begin_configuration();
            session.add_input(&input)?;
            session.add_output(&output)?;
            session.commit_configuration();
            Ok(Self {
                device,
                session,
                input,
                output,
                callback,
                _sender: sender,
                frames,
            })
        }

        pub fn open_stream(&mut self) -> Result<(), NokhwaError> {
            self.session.start()
        }

        pub fn frame(&mut self) -> Result<Buffer, NokhwaError> {
            let format = self.device.active_format()?;
            let sample = self
                .frames
                .recv_timeout(Duration::from_secs(5))
                .map_err(|e| NokhwaError::ReadFrameError(e.to_string()))?;
            let (bytes, _, timestamp) = self.frames.drain().last().unwrap_or(sample);
            Ok(Buffer::with_timestamp(
                format.resolution(),
                &bytes,
                format.format(),
                timestamp,
            ))
        }
    }

    impl Drop for Camera {
        fn drop(&mut self) {
            unsafe extern "C" {
                fn dispatch_sync_f(
                    queue: *mut c_void,
                    context: *mut c_void,
                    work: extern "C" fn(*mut c_void),
                );
            }
            extern "C" fn barrier(_: *mut c_void) {}
            self.session.stop();
            self.session.remove_output(&self.output);
            self.session.remove_input(&self.input);
            // SAFETY: this worker is distinct from the serial delegate queue.
            // Wait for queued callbacks before releasing the borrowed sender.
            unsafe {
                dispatch_sync_f(
                    self.callback.queue().0.cast(),
                    std::ptr::null_mut(),
                    barrier,
                )
            };
            self.device.unlock();
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) use av::Camera;
