//! The camera on Windows, through Media Foundation.

use std::ptr::null_mut;

use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaBuffer, IMFMediaSource, IMFMediaType, IMFSourceReader,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_E_END_OF_STREAM, MF_MT_FRAME_SIZE, MF_MT_SUBTYPE, MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READERF_ERROR, MF_VERSION, MFCreateAttributes,
    MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFSTARTUP_LITE, MFShutdown,
    MFStartup, MFVideoFormat_YUY2,
};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::{Error, Result};

use super::{CameraError, Feed, Frame, HEIGHT, WIDTH};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

pub fn run(feed: &Feed) -> std::result::Result<(), CameraError> {
    let _system = System::start().map_err(failed)?;
    let reader = find().map_err(failed)?.ok_or(CameraError::NotFound)?;
    let mut received = false;
    while feed.is_wanted() {
        match read(&reader) {
            Ok(Some(frame)) => {
                received = true;
                feed.send(frame);
            }
            Ok(None) => {}
            Err(_) if received => return Err(CameraError::Lost),
            Err(error) => return Err(failed(error)),
        }
    }
    Ok(())
}

fn failed(error: Error) -> CameraError {
    if error.code() == E_ACCESSDENIED {
        CameraError::NotAllowed
    } else {
        CameraError::Failed(error.message())
    }
}

/// Keeps Media Foundation running on this thread.
struct System;

impl System {
    fn start() -> Result<Self> {
        // SAFETY: both are undone in `drop`, on the same thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_LITE) {
                CoUninitialize();
                return Err(error);
            }
        }
        Ok(Self)
    }
}

impl Drop for System {
    fn drop(&mut self) {
        // SAFETY: everything else made on this thread is gone by now.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

/// The thermal camera is the one with a 256 x 384 picture.
fn find() -> Result<Option<IMFSourceReader>> {
    for device in devices()? {
        match open(&device) {
            Ok(None) => {}
            // Another webcam that is broken or in use must not get in the way.
            Err(error) if error.code() != E_ACCESSDENIED => {}
            found_or_not_allowed => return found_or_not_allowed,
        }
    }
    Ok(None)
}

fn devices() -> Result<Vec<IMFActivate>> {
    // SAFETY: Windows fills in a list of `count` devices. Each is moved out
    // once before the list itself is freed.
    unsafe {
        let mut wanted: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut wanted, 1)?;
        if let Some(wanted) = &wanted {
            wanted.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )?;
        }
        let (mut list, mut count) = (null_mut::<Option<IMFActivate>>(), 0);
        MFEnumDeviceSources(wanted.as_ref(), &mut list, &mut count)?;
        let devices = (0..count as usize).filter_map(|i| list.add(i).read());
        let devices = devices.collect();
        CoTaskMemFree(Some(list.cast_const().cast()));
        Ok(devices)
    }
}

/// `None` if this is some other camera.
fn open(device: &IMFActivate) -> Result<Option<IMFSourceReader>> {
    // SAFETY: plain calls with objects that Windows handed out.
    unsafe {
        let source: IMFMediaSource = device.ActivateObject()?;
        let reader = match MFCreateSourceReaderFromMediaSource(&source, None) {
            Ok(reader) => reader,
            Err(error) => {
                let _ = source.Shutdown();
                return Err(error);
            }
        };
        // Asking for a type past the last one is an error, and ends the list.
        let types = (0..).map_while(|i| reader.GetNativeMediaType(VIDEO, i).ok());
        let Some(format) = types.into_iter().find(is_thermal) else {
            return Ok(None);
        };
        reader.SetCurrentMediaType(VIDEO, None, &format)?;
        Ok(Some(reader))
    }
}

fn is_thermal(format: &IMFMediaType) -> bool {
    let size = (WIDTH as u64) << 32 | HEIGHT as u64;
    // SAFETY: these only read the format.
    unsafe {
        format.GetUINT64(&MF_MT_FRAME_SIZE) == Ok(size)
            && format.GetGUID(&MF_MT_SUBTYPE) == Ok(MFVideoFormat_YUY2)
    }
}

/// Waits for the next frame. `None` if there was a gap instead.
fn read(reader: &IMFSourceReader) -> Result<Option<Frame>> {
    let (mut flags, mut sample) = (0, None);
    // SAFETY: Windows fills in the two variables, which outlive the call.
    let buffer = unsafe {
        reader.ReadSample(VIDEO, 0, None, Some(&mut flags), None, Some(&mut sample))?;
        let ended = MF_SOURCE_READERF_ERROR.0 | MF_SOURCE_READERF_ENDOFSTREAM.0;
        if flags & ended as u32 != 0 {
            return Err(Error::from_hresult(MF_E_END_OF_STREAM));
        }
        match sample {
            Some(sample) => sample.ConvertToContiguousBuffer()?,
            None => return Ok(None),
        }
    };
    copy(&buffer)
}

fn copy(buffer: &IMFMediaBuffer) -> Result<Option<Frame>> {
    let (mut start, mut length) = (null_mut(), 0);
    // SAFETY: the memory is only read while it is locked. A contiguous buffer
    // has no gaps between its rows.
    unsafe {
        buffer.Lock(&mut start, None, Some(&mut length))?;
        let data = std::slice::from_raw_parts(start, length as usize);
        let frame = Frame::from_yuyv(data, WIDTH * 2);
        buffer.Unlock()?;
        Ok(frame)
    }
}
