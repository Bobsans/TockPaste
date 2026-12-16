//! AVFoundation keeps a non-owning delegate reference. Keep the sender in the
//! delegate itself so a callback only borrows it, even on a failed send.

use dispatch2::{DispatchQueue, DispatchRetained};
use nokhwa_bindings_macos::AVCaptureSession;
use nokhwa_core::error::NokhwaError;
use objc2::{
    AnyThread, DefinedClass, define_class, extern_protocol, msg_send, rc::Retained,
    runtime::AnyObject,
};
use objc2_foundation::{NSObject, NSObjectProtocol};
use std::{ffi::c_void, time::Duration};

unsafe extern "C" {
    fn CMSampleBufferGetImageBuffer(sample: *mut c_void) -> *mut c_void;
    fn CVPixelBufferLockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: *mut c_void, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(buffer: *mut c_void) -> *const u8;
    fn CVPixelBufferGetDataSize(buffer: *mut c_void) -> usize;
}

extern_protocol!(
    /// Sample delivery for an AVFoundation video output.
    ///
    /// # Safety
    ///
    /// Implement the AVFoundation sample selectors with their native ABI and
    /// never use a borrowed sample after the callback returns.
    #[allow(
        clippy::missing_safety_doc,
        reason = "Clippy does not see docs forwarded by extern_protocol!"
    )]
    unsafe trait AVCaptureVideoDataOutputSampleBufferDelegate: NSObjectProtocol {}
);

define_class!(
    // SAFETY: NSObject permits subclassing. The only ivar is thread-safe.
    #[unsafe(super = NSObject)]
    #[name = "TockPasteFrameDelegate"]
    #[ivars = flume::Sender<Vec<u8>>]
    struct FrameDelegate;

    // SAFETY: NSObject supplies its protocol methods. The sample selector
    // borrows the two objects and the opaque CMSampleBufferRef for one call.
    unsafe impl NSObjectProtocol for FrameDelegate {}
    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for FrameDelegate {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        unsafe fn capture(
            &self,
            _output: &AnyObject,
            sample: *mut c_void,
            _connection: &AnyObject,
        ) {
            if sample.is_null() || self.ivars().is_full() {
                return;
            }
            // SAFETY: AVFoundation lends the sample and its image for this callback.
            // Only copy a contiguous, locked image. No CoreVideo pointer escapes.
            const READ_ONLY: u64 = 1;
            unsafe {
                let image = CMSampleBufferGetImageBuffer(sample);
                if image.is_null() || CVPixelBufferLockBaseAddress(image, READ_ONLY) != 0 {
                    return;
                }
                let data = CVPixelBufferGetBaseAddress(image);
                let size = CVPixelBufferGetDataSize(image);
                let bytes = (!data.is_null() && (1..=isize::MAX as usize).contains(&size))
                    .then(|| std::slice::from_raw_parts(data, size).to_vec());
                CVPixelBufferUnlockBaseAddress(image, READ_ONLY);
                if let Some(bytes) = bytes {
                    self.deliver(bytes);
                }
            }
        }
    }
);

impl FrameDelegate {
    fn new(sender: flume::Sender<Vec<u8>>) -> Retained<Self> {
        let delegate = Self::alloc().set_ivars(sender);
        // SAFETY: Initialize the NSObject superclass after installing the ivar.
        unsafe { msg_send![super(delegate), init] }
    }

    fn deliver(&self, bytes: Vec<u8>) {
        // Never block the serial queue while the camera worker is stopping.
        let _ = self.ivars().try_send(bytes);
    }
}

pub(super) struct FrameStream {
    output: Retained<AnyObject>,
    _delegate: Retained<FrameDelegate>,
    queue: DispatchRetained<DispatchQueue>,
    frames: flume::Receiver<Vec<u8>>,
}

impl FrameStream {
    pub(super) fn attach(session: &AVCaptureSession) -> Result<Self, NokhwaError> {
        let (sender, frames) = flume::bounded(1);
        let delegate = FrameDelegate::new(sender);
        let queue = DispatchQueue::new("TockPaste.camera", None);
        // SAFETY: Camera::new has configured exactly one AVCaptureVideoDataOutput.
        // Use the session's public accessor instead of assuming nokhwa's layout.
        let output = unsafe {
            let session = session.inner().cast::<AnyObject>();
            let outputs: Retained<AnyObject> = msg_send![session, outputs];
            let output: Option<Retained<AnyObject>> = msg_send![&*outputs, firstObject];
            let output = output
                .ok_or_else(|| NokhwaError::OpenStreamError("Missing video output".into()))?;
            let _: () = msg_send![&*output, setSampleBufferDelegate: &*delegate, queue: &*queue];
            output
        };
        Ok(Self {
            output,
            _delegate: delegate,
            queue,
            frames,
        })
    }

    pub(super) fn next(&self) -> Result<Vec<u8>, NokhwaError> {
        self.frames
            .recv_timeout(Duration::from_secs(5))
            .map_err(|error| NokhwaError::ReadFrameError(error.to_string()))
    }

    pub(super) fn detach(&self) {
        // SAFETY: Clear both arguments together on the still-live video output.
        unsafe {
            let _: () = msg_send![&*self.output,
                setSampleBufferDelegate: None::<&FrameDelegate>, queue: None::<&DispatchQueue>];
        }
        // This runs on the camera worker, never on the delegate queue.
        self.queue.exec_sync(|| {});
    }
}

#[test]
fn delegate_owns_one_sender_until_the_last_callback_finishes() {
    let (sender, frames) = flume::bounded(1);
    let delegate = FrameDelegate::new(sender);
    for i in 0..100 {
        delegate.deliver(vec![i]);
        delegate.deliver(vec![255]);
        assert_eq!(frames.try_recv().unwrap(), [i]);
        assert_eq!(frames.sender_count(), 1);
    }
    let weak = delegate.ivars().downgrade();
    drop(frames);
    delegate.deliver(vec![0]);
    assert!(weak.upgrade().is_some());
    drop(delegate);
    assert!(weak.upgrade().is_none());
}
