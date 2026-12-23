//! The camera on Windows, through Media Foundation.

use std::ptr::null_mut;

use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Media::MediaFoundation::{
    IMFActivate, IMFAttributes, IMFMediaBuffer, IMFMediaSource, IMFMediaType, IMFSourceReader,
    MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID, MF_E_END_OF_STREAM, MF_MT_FRAME_SIZE,
    MF_MT_SUBTYPE, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_ERROR, MF_VERSION, MFCreateAttributes, MFCreateSourceReaderFromMediaSource,
    MFEnumDeviceSources, MFSTARTUP_LITE, MFShutdown, MFStartup, MFVideoFormat_YUY2,
};
use windows::Win32::System::Com::{
    COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
};
use windows::core::{Error, PWSTR, Result};

use super::{CameraError, Feed, Offer};
use crate::temperatures::Size;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

pub fn run(feed: &Feed) -> std::result::Result<(), CameraError> {
    let _system = System::start().map_err(failed)?;
    let (reader, size) = open(feed).map_err(failed)?.ok_or(CameraError::NotFound)?;
    let mut received = false;
    while feed.is_wanted() {
        match read(&reader, size, feed) {
            Ok(is_picture) => received |= is_picture,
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

/// A camera that is plugged in, and its pictures with two bytes per pixel.
struct Plugged {
    reader: IMFSourceReader,
    formats: Vec<(Size, IMFMediaType)>,
}

/// Opens the camera that the feed chooses. The others are closed again.
fn open(feed: &Feed) -> Result<Option<(IMFSourceReader, Size)>> {
    let (mut plugged, mut offers) = (Vec::new(), Vec::new());
    let mut denied = None;
    for device in devices()? {
        match look_at(&device) {
            Ok(found) => {
                offers.push(Offer {
                    device: name(&device).unwrap_or_default(),
                    sizes: found.formats.iter().map(|format| format.0).collect(),
                });
                plugged.push(found);
            }
            Err(error) if error.code() == E_ACCESSDENIED => denied = Some(error),
            // Another webcam that is broken or in use must not get in the way.
            Err(_) => {}
        }
    }
    let Some((i, size)) = feed.choose(&offers) else {
        return denied.map_or(Ok(None), Err);
    };
    let Plugged { reader, formats } = plugged.swap_remove(i);
    let Some((_, format)) = formats.into_iter().find(|format| format.0 == size) else {
        return Ok(None);
    };
    // SAFETY: a plain call with objects that Windows handed out.
    unsafe { reader.SetCurrentMediaType(VIDEO, None, &format)? };
    Ok(Some((reader, size)))
}

fn name(device: &IMFActivate) -> Result<String> {
    let (mut text, mut length) = (PWSTR::null(), 0);
    // SAFETY: Windows makes the text, which is freed once it was copied.
    unsafe {
        device.GetAllocatedString(
            &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
            &mut text,
            &mut length,
        )?;
        let name = String::from_utf16_lossy(text.as_wide());
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        Ok(name)
    }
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

fn look_at(device: &IMFActivate) -> Result<Plugged> {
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
        let formats = types.filter_map(|format| Some((size(&format)?, format)));
        let formats = formats.collect();
        Ok(Plugged { reader, formats })
    }
}

/// `None` if a pixel is not two bytes.
fn size(format: &IMFMediaType) -> Option<Size> {
    // SAFETY: these only read the format.
    let (size, kind) = unsafe {
        let kind = format.GetGUID(&MF_MT_SUBTYPE).ok()?;
        (format.GetUINT64(&MF_MT_FRAME_SIZE).ok()?, kind)
    };
    let size = Size::new((size >> 32) as usize, size as u32 as usize);
    (kind == MFVideoFormat_YUY2).then_some(size)
}

/// Waits for the next picture and hands it over. `false` if there was a gap
/// instead.
fn read(reader: &IMFSourceReader, size: Size, feed: &Feed) -> Result<bool> {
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
            None => return Ok(false),
        }
    };
    hand_over(&buffer, size, feed)?;
    Ok(true)
}

fn hand_over(buffer: &IMFMediaBuffer, size: Size, feed: &Feed) -> Result<()> {
    let (mut start, mut length) = (null_mut(), 0);
    // SAFETY: the memory is only read while it is locked. A contiguous buffer
    // has no gaps between its rows.
    unsafe {
        buffer.Lock(&mut start, None, Some(&mut length))?;
        let data = std::slice::from_raw_parts(start, length as usize);
        feed.receive(data, size.columns * 2);
        buffer.Unlock()
    }
}
