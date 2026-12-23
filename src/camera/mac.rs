//! The camera on a Mac, through AVFoundation.

use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchQueueAttr};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceFormat,
    AVCaptureDeviceInput, AVCaptureOutput, AVCaptureSession, AVCaptureVideoDataOutput,
    AVCaptureVideoDataOutputSampleBufferDelegate, AVMediaTypeVideo,
};
use objc2_core_media::{CMSampleBuffer, CMVideoFormatDescriptionGetDimensions};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_422YpCbCr8_yuvs as YUYV,
};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSString};

use super::{CameraError, Feed, Frame, HEIGHT, WIDTH};

/// How often to look whether the camera is still wanted and still sending.
const PAUSE: Duration = Duration::from_millis(50);
const SILENCE: Duration = Duration::from_secs(5);

pub fn run(feed: &Feed) -> Result<(), CameraError> {
    if !ask_permission(feed)? {
        return Ok(());
    }
    let (device, format) = find().ok_or(CameraError::NotFound)?;
    // SAFETY: plain calls into AVFoundation with objects it handed out. All
    // calls that need a configured, locked device are made while it is.
    unsafe {
        let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device).map_err(failed)?;
        let output = AVCaptureVideoDataOutput::new();
        let key: &NSString = AsRef::as_ref(kCVPixelBufferPixelFormatTypeKey);
        let yuyv = NSNumber::new_u32(YUYV);
        let settings = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[&*yuyv]);
        output.setVideoSettings(Some(&settings));
        output.setAlwaysDiscardsLateVideoFrames(true);
        let receiver = Receiver::new(feed.clone());
        let queue = DispatchQueue::new(
            "com.github.gothicpixie.thermal-picker.camera",
            DispatchQueueAttr::SERIAL,
        );
        output.setSampleBufferDelegate_queue(
            Some(ProtocolObject::from_ref(&*receiver)),
            Some(&queue),
        );

        let session = AVCaptureSession::new();
        if !session.canAddInput(&input) || !session.canAddOutput(&output) {
            return Err(CameraError::Failed("another app may be using it.".into()));
        }
        session.addInput(&input);
        session.addOutput(&output);
        // Starting picks a format by itself unless the device stays locked.
        device.lockForConfiguration().map_err(failed)?;
        device.setActiveFormat(&format);
        session.startRunning();
        device.unlockForConfiguration();

        let result = watch(feed, &device, &receiver);
        session.stopRunning();
        output.setSampleBufferDelegate_queue(None, None);
        result
    }
}

/// Returns when the camera is no longer wanted or no longer sends.
fn watch(feed: &Feed, device: &AVCaptureDevice, receiver: &Receiver) -> Result<(), CameraError> {
    let (mut seen, mut since) = (0, Instant::now());
    while feed.is_wanted() {
        sleep(PAUSE);
        let received = receiver.ivars().received.load(Ordering::Relaxed);
        if received != seen {
            (seen, since) = (received, Instant::now());
        }
        // SAFETY: only reads a property.
        let connected = unsafe { device.isConnected() };
        if !connected || since.elapsed() > SILENCE {
            return Err(CameraError::Lost);
        }
    }
    Ok(())
}

/// Shows the system's question the first time. `false` if the camera was no
/// longer wanted before there was an answer.
fn ask_permission(feed: &Feed) -> Result<bool, CameraError> {
    // SAFETY: the constant is set on every supported system, and the block may
    // be called from any thread.
    let video = unsafe { AVMediaTypeVideo }.ok_or(CameraError::NotFound)?;
    let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(video) };
    match status {
        AVAuthorizationStatus::Authorized => return Ok(true),
        AVAuthorizationStatus::NotDetermined => {}
        _ => return Err(CameraError::NotAllowed),
    }
    let (answer, answered) = mpsc::channel();
    let block = RcBlock::new(move |granted: Bool| {
        let _ = answer.send(granted.as_bool());
    });
    unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(video, &block) };
    while feed.is_wanted() {
        match answered.recv_timeout(PAUSE) {
            Ok(true) => return Ok(true),
            Ok(false) => return Err(CameraError::NotAllowed),
            Err(_) => {}
        }
    }
    Ok(false)
}

/// The thermal camera is the one with a 256 x 384 picture.
fn find() -> Option<(Retained<AVCaptureDevice>, Retained<AVCaptureDeviceFormat>)> {
    // SAFETY: these only read what is plugged in.
    unsafe {
        // Its replacement needs a different name for this kind of camera on
        // every other version of macOS.
        #[expect(deprecated)]
        let devices = AVCaptureDevice::devicesWithMediaType(AVMediaTypeVideo?);
        devices.iter().find_map(|device| {
            let format = device.formats().iter().find(|format| {
                let description = format.formatDescription();
                let size = CMVideoFormatDescriptionGetDimensions(&description);
                (size.width, size.height) == (WIDTH as i32, HEIGHT as i32)
                    && description.media_sub_type() == YUYV
            })?;
            Some((device, format))
        })
    }
}

fn failed(error: Retained<NSError>) -> CameraError {
    CameraError::Failed(error.localizedDescription().to_string())
}

struct Received {
    feed: Feed,
    received: AtomicU64,
}

define_class!(
    // SAFETY: NSObject can be subclassed freely, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[ivars = Received]
    struct Receiver;

    unsafe impl NSObjectProtocol for Receiver {}

    unsafe impl AVCaptureVideoDataOutputSampleBufferDelegate for Receiver {
        #[unsafe(method(captureOutput:didOutputSampleBuffer:fromConnection:))]
        fn receive(&self, _: &AVCaptureOutput, sample: &CMSampleBuffer, _: &AVCaptureConnection) {
            // SAFETY: AVFoundation hands over a valid sample.
            let picture = unsafe { sample.image_buffer() };
            if let Some(frame) = picture.and_then(|picture| copy(&picture)) {
                self.ivars().received.fetch_add(1, Ordering::Relaxed);
                self.ivars().feed.send(frame);
            }
        }
    }
);

impl Receiver {
    fn new(feed: Feed) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Received {
            feed,
            received: AtomicU64::new(0),
        });
        // SAFETY: this is NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

/// `None` if the picture is not in the format that was asked for.
fn copy(picture: &CVPixelBuffer) -> Option<Frame> {
    let size = (
        CVPixelBufferGetWidth(picture),
        CVPixelBufferGetHeight(picture),
    );
    if size != (WIDTH, HEIGHT) || CVPixelBufferGetPixelFormatType(picture) != YUYV {
        return None;
    }
    // SAFETY: the memory is only read while it is locked, and a packed picture
    // has `stride` bytes for each of its rows.
    unsafe {
        if CVPixelBufferLockBaseAddress(picture, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return None;
        }
        let stride = CVPixelBufferGetBytesPerRow(picture);
        let start = NonNull::new(CVPixelBufferGetBaseAddress(picture).cast::<u8>());
        let frame = start.and_then(|start| {
            let data = std::slice::from_raw_parts(start.as_ptr(), stride * HEIGHT);
            Frame::from_yuyv(data, stride)
        });
        CVPixelBufferUnlockBaseAddress(picture, CVPixelBufferLockFlags::ReadOnly);
        frame
    }
}
