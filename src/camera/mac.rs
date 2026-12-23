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

use super::{CameraError, Feed, Offer};
use crate::temperatures::Size;

/// How often to look whether the camera is still wanted and still sending.
const PAUSE: Duration = Duration::from_millis(50);
const SILENCE: Duration = Duration::from_secs(5);

pub fn run(feed: &Feed) -> Result<(), CameraError> {
    if !ask_permission(feed)? {
        return Ok(());
    }
    let devices = devices();
    let offers: Vec<Offer> = devices.iter().map(|device| offer(device)).collect();
    let (i, size) = feed.choose(&offers).ok_or(CameraError::NotFound)?;
    let device = &devices[i];
    let format = formats(device).into_iter().find(|format| format.0 == size);
    let (_, format) = format.ok_or(CameraError::NotFound)?;
    // SAFETY: plain calls into AVFoundation with objects it handed out. All
    // calls that need a configured, locked device are made while it is.
    unsafe {
        let input = AVCaptureDeviceInput::deviceInputWithDevice_error(device).map_err(failed)?;
        let output = AVCaptureVideoDataOutput::new();
        let key: &NSString = AsRef::as_ref(kCVPixelBufferPixelFormatTypeKey);
        let yuyv = NSNumber::new_u32(YUYV);
        let settings = NSDictionary::<NSString, AnyObject>::from_slices(&[key], &[&*yuyv]);
        output.setVideoSettings(Some(&settings));
        output.setAlwaysDiscardsLateVideoFrames(true);
        let receiver = Receiver::new(feed.clone(), size);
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

        let result = watch(feed, device, &receiver);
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

fn devices() -> Vec<Retained<AVCaptureDevice>> {
    // SAFETY: this only reads what is plugged in.
    unsafe {
        let Some(video) = AVMediaTypeVideo else {
            return Vec::new();
        };
        // Its replacement needs a different name for this kind of camera on
        // every other version of macOS.
        #[expect(deprecated)]
        AVCaptureDevice::devicesWithMediaType(video).to_vec()
    }
}

fn offer(device: &AVCaptureDevice) -> Offer {
    Offer {
        // SAFETY: this only reads a property.
        device: unsafe { device.localizedName() }.to_string(),
        sizes: formats(device).into_iter().map(|format| format.0).collect(),
    }
}

/// The pictures with two bytes per pixel that this camera can send.
fn formats(device: &AVCaptureDevice) -> Vec<(Size, Retained<AVCaptureDeviceFormat>)> {
    // SAFETY: these only read what the camera offers.
    let formats = unsafe { device.formats() };
    let size = |format: Retained<AVCaptureDeviceFormat>| {
        let description = unsafe { format.formatDescription() };
        let size = unsafe { CMVideoFormatDescriptionGetDimensions(&description) };
        let is_yuyv = unsafe { description.media_sub_type() } == YUYV;
        let columns = usize::try_from(size.width).ok()?;
        let rows = usize::try_from(size.height).ok()?;
        is_yuyv.then_some((Size::new(columns, rows), format))
    };
    formats.iter().filter_map(size).collect()
}

fn failed(error: Retained<NSError>) -> CameraError {
    CameraError::Failed(error.localizedDescription().to_string())
}

struct Received {
    feed: Feed,
    size: Size,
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
            let Received { feed, size, .. } = self.ivars();
            if picture.is_some_and(|picture| hand_over(&picture, *size, feed)) {
                self.ivars().received.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
);

impl Receiver {
    fn new(feed: Feed, size: Size) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Received {
            feed,
            size,
            received: AtomicU64::new(0),
        });
        // SAFETY: this is NSObject's init.
        unsafe { msg_send![super(this), init] }
    }
}

/// `false` if the picture is not in the format that was asked for.
fn hand_over(picture: &CVPixelBuffer, wanted: Size, feed: &Feed) -> bool {
    let size = Size::new(
        CVPixelBufferGetWidth(picture),
        CVPixelBufferGetHeight(picture),
    );
    if size != wanted || CVPixelBufferGetPixelFormatType(picture) != YUYV {
        return false;
    }
    // SAFETY: the memory is only read while it is locked, and a packed picture
    // has `stride` bytes for each of its rows.
    unsafe {
        if CVPixelBufferLockBaseAddress(picture, CVPixelBufferLockFlags::ReadOnly) != 0 {
            return false;
        }
        let stride = CVPixelBufferGetBytesPerRow(picture);
        let start = NonNull::new(CVPixelBufferGetBaseAddress(picture).cast::<u8>());
        if let Some(start) = start {
            let data = std::slice::from_raw_parts(start.as_ptr(), stride * size.rows);
            feed.receive(data, stride);
        }
        CVPixelBufferUnlockBaseAddress(picture, CVPixelBufferLockFlags::ReadOnly);
        start.is_some()
    }
}
