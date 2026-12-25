//! The camera on Android. Most phones do not offer USB cameras to apps as cameras,
//! so the app talks to them over USB by itself. Android's Java functions for USB
//! cannot receive video. Its kernel can, through the file that Java opens.

use std::collections::HashSet;
use std::ffi::{c_int, c_uint, c_ulong, c_void};
use std::io::{self, Error, ErrorKind};
use std::mem::size_of;
use std::ptr::null_mut;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::uvc::{Assembler, Format, Lane, Stream};
use super::{CameraError, Feed, Offer};
use crate::system::{self, UsbCameras};
use crate::temperatures::Size;

/// How long to wait for data before looking whether the camera is still wanted.
const PAUSE_MS: c_int = 50;
const SILENCE: Duration = Duration::from_secs(5);
/// How long the camera stays on while another app is in front. It empties the
/// battery, but starting it again takes 20 seconds.
const STAYS_ON: Duration = Duration::from_secs(60);

/// A camera can only be used once at a time, and the last use takes a moment to end.
static IN_USE: Mutex<()> = Mutex::new(());

pub fn run(feed: &Feed) -> Result<(), CameraError> {
    let _in_use = IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
    if !feed.is_wanted() {
        return Ok(());
    }
    // This asks for permission, which can take any time.
    let cameras = UsbCameras::open().ok_or(CameraError::NotAllowed)?;
    if !feed.is_wanted() {
        return Ok(());
    }
    let (mut found, mut offers) = (Vec::new(), Vec::new());
    for (device, file) in cameras.list() {
        // Another device that is broken must not get in the way.
        let Some(stream) = descriptors(file).ok().and_then(|all| Stream::find(&all)) else {
            continue;
        };
        let sizes = stream.formats.iter().map(|format| format.size).collect();
        offers.push(Offer { device, sizes });
        found.push((file, stream));
    }
    let (i, size) = feed.choose(&offers).ok_or(CameraError::NotFound)?;
    let (file, stream) = &found[i];
    let format = stream.formats.iter().find(|format| format.size == size);
    let format = *format.ok_or(CameraError::NotFound)?;
    let mut received = false;
    match watch(feed, &Usb(*file), stream, format, &mut received) {
        Ok(()) if feed.is_wanted() => Err(CameraError::Rested),
        Ok(()) => Ok(()),
        Err(_) if received => Err(CameraError::Lost),
        Err(error) => Err(CameraError::Failed(error.to_string())),
    }
}

/// Returns when the camera is no longer wanted, or was in the background for too long.
/// `received` tells whether there was a picture.
fn watch(
    feed: &Feed,
    usb: &Usb,
    stream: &Stream,
    format: Format,
    received: &mut bool,
) -> io::Result<()> {
    let _claimed = Claimed::new(usb, stream.interface)?;
    let lane = negotiate(usb, stream, format)?;
    usb.set_alternate(stream.interface, lane.alternate)?;
    let mut transfers = Transfers::start(usb, lane)?;
    let Size { columns, .. } = format.size;
    let mut assembler = Assembler::new(format.size);
    let (mut last_picture, mut last_in_front) = (Instant::now(), Instant::now());
    while feed.is_wanted() {
        transfers.receive(|packet| match packet {
            Some(packet) => assembler.add(packet, |picture| {
                feed.receive(picture, columns * 2);
                last_picture = Instant::now();
                *received = true;
            }),
            None => assembler.miss(),
        })?;
        if system::is_in_front() {
            last_in_front = Instant::now();
        }
        if last_in_front.elapsed() > STAYS_ON {
            break;
        }
        if last_picture.elapsed() > SILENCE {
            return Err(Error::new(ErrorKind::TimedOut, "it sends no pictures."));
        }
    }
    Ok(())
}

/// Agrees with the camera on a picture, and on how to send it.
fn negotiate(usb: &Usb, stream: &Stream, format: Format) -> io::Result<Lane> {
    const PROBE: u16 = 0x100;
    const COMMIT: u16 = 0x200;
    let mut settings = stream.request(format);
    usb.set(PROBE, stream.interface, &mut settings)?;
    usb.get(PROBE, stream.interface, &mut settings)?;
    if stream.is_refused(format, &settings) {
        return Err(Error::other("it offers only other pictures."));
    }
    usb.set(COMMIT, stream.interface, &mut settings)?;
    let lane = stream.lane(&settings);
    lane.ok_or_else(|| Error::other("it does not say how it sends pictures."))
}

/// What a device says about itself. The kernel has read it already.
fn descriptors(file: c_int) -> io::Result<Vec<u8>> {
    let mut all = vec![0; 1 << 16];
    // SAFETY: the kernel writes at most as much as there is room for.
    let count = unsafe { libc::pread(file, all.as_mut_ptr().cast(), all.len(), 0) };
    all.truncate(usize::try_from(count).map_err(|_| Error::last_os_error())?);
    Ok(all)
}

// The rest is as in the kernel's linux/usbdevice_fs.h.

#[repr(C)]
struct ControlTransfer {
    kind: u8,
    request: u8,
    value: u16,
    index: u16,
    length: u16,
    timeout_ms: u32,
    data: *mut c_void,
}

#[repr(C)]
struct SetInterface {
    interface: c_uint,
    alternate: c_uint,
}

#[repr(C)]
struct DriverCall {
    interface: c_int,
    code: c_int,
    data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Packet {
    length: c_uint,
    received: c_uint,
    status: c_uint,
}

/// How many packets to ask for at once. That is 4 ms of video.
const PACKETS: usize = 32;
/// Together 64 ms, in case the app has no time for a moment.
const TRANSFERS: usize = 16;

#[repr(C)]
struct Request {
    kind: u8,
    endpoint: u8,
    status: c_int,
    flags: c_uint,
    buffer: *mut c_void,
    buffer_length: c_int,
    received: c_int,
    start_frame: c_int,
    packets: c_int,
    errors: c_int,
    signal: c_uint,
    context: *mut c_void,
    details: [Packet; PACKETS],
}

const STEADY_PACE: u8 = 0;
const START_SOON: c_uint = 2;

const fn code(direction: c_ulong, number: c_ulong, size: usize) -> c_ulong {
    direction << 30 | (size as c_ulong) << 16 | (b'U' as c_ulong) << 8 | number
}

const CONTROL: c_ulong = code(3, 0, size_of::<ControlTransfer>());
const SET_INTERFACE: c_ulong = code(2, 4, size_of::<SetInterface>());
/// The size leaves out the packets, whose number can be any.
const SUBMIT: c_ulong = code(2, 10, std::mem::offset_of!(Request, details));
const DISCARD: c_ulong = code(0, 11, 0);
const REAP_NOW: c_ulong = code(1, 13, size_of::<*mut c_void>());
const CLAIM: c_ulong = code(2, 15, size_of::<c_uint>());
const RELEASE: c_ulong = code(2, 16, size_of::<c_uint>());
const CALL_DRIVER: c_ulong = code(3, 18, size_of::<DriverCall>());
const DISCONNECT: c_ulong = code(0, 22, 0);

/// A USB device's open file.
struct Usb(c_int);

impl Usb {
    /// # Safety
    /// `data` has to be what the kernel expects for this `code`.
    unsafe fn call<T>(&self, code: c_ulong, data: *mut T) -> io::Result<c_int> {
        // Android's own declaration has a narrower code than the kernel's.
        let result = unsafe { libc::ioctl(self.0, code as _, data) };
        if result < 0 {
            return Err(Error::last_os_error());
        }
        Ok(result)
    }

    fn set(&self, what: u16, interface: u8, data: &mut [u8]) -> io::Result<()> {
        self.control(0x21, 0x01, what, interface, data)
    }

    fn get(&self, what: u16, interface: u8, data: &mut [u8]) -> io::Result<()> {
        self.control(0xa1, 0x81, what, interface, data)
    }

    fn control(
        &self,
        kind: u8,
        request: u8,
        value: u16,
        interface: u8,
        data: &mut [u8],
    ) -> io::Result<()> {
        let mut transfer = ControlTransfer {
            kind,
            request,
            value,
            index: interface.into(),
            length: data.len() as u16,
            timeout_ms: 1000,
            data: data.as_mut_ptr().cast(),
        };
        // SAFETY: the kernel reads or writes at most `length` bytes, before it returns.
        unsafe { self.call(CONTROL, &mut transfer) }.map(|_| ())
    }

    fn set_alternate(&self, interface: u8, alternate: u8) -> io::Result<()> {
        let mut setting = SetInterface {
            interface: interface.into(),
            alternate: alternate.into(),
        };
        // SAFETY: the kernel only reads the setting.
        unsafe { self.call(SET_INTERFACE, &mut setting) }.map(|_| ())
    }
}

/// Keeps everyone else from using this part of the camera.
struct Claimed<'a> {
    usb: &'a Usb,
    interface: u8,
}

impl<'a> Claimed<'a> {
    fn new(usb: &'a Usb, interface: u8) -> io::Result<Self> {
        let mut call = DriverCall {
            interface: interface.into(),
            code: DISCONNECT as c_int,
            data: null_mut(),
        };
        let mut number = c_uint::from(interface);
        // SAFETY: the kernel only reads both. The first call fails if Android's own
        // driver does not use the camera, which is just as well.
        unsafe {
            let _ = usb.call(CALL_DRIVER, &mut call);
            usb.call(CLAIM, &mut number)?;
        }
        Ok(Self { usb, interface })
    }
}

impl Drop for Claimed<'_> {
    fn drop(&mut self) {
        // The camera stops sending. If it was unplugged, there is nothing to stop.
        let _ = self.usb.set_alternate(self.interface, 0);
        let mut number = c_uint::from(self.interface);
        // SAFETY: the kernel only reads the number.
        let _ = unsafe { self.usb.call(RELEASE, &mut number) };
    }
}

/// Requests for video that the kernel is working on.
struct Transfers<'a> {
    usb: &'a Usb,
    packet: usize,
    /// Those the kernel has. It writes to them, and to their buffers, until it gives
    /// them back.
    pending: HashSet<*mut Request>,
}

impl<'a> Transfers<'a> {
    fn start(usb: &'a Usb, lane: Lane) -> io::Result<Self> {
        let mut all = Self {
            usb,
            packet: lane.packet,
            pending: HashSet::new(),
        };
        for _ in 0..TRANSFERS {
            let buffer = vec![0u8; lane.packet * PACKETS].into_boxed_slice();
            let request = Box::into_raw(Box::new(Request {
                kind: STEADY_PACE,
                endpoint: lane.endpoint,
                status: 0,
                flags: START_SOON,
                buffer: Box::into_raw(buffer).cast(),
                buffer_length: (lane.packet * PACKETS) as c_int,
                received: 0,
                start_frame: 0,
                packets: PACKETS as c_int,
                errors: 0,
                signal: 0,
                context: null_mut(),
                details: [Packet::default(); PACKETS],
            }));
            // SAFETY: it was just made, and nobody else has it.
            unsafe { all.submit(request)? };
        }
        Ok(all)
    }

    /// Hands a request to the kernel, or frees it if the kernel does not take it.
    ///
    /// # Safety
    /// `request` has to come from `start`, and the kernel must not have it.
    unsafe fn submit(&mut self, request: *mut Request) -> io::Result<()> {
        unsafe {
            (*request).details = [Packet {
                length: self.packet as c_uint,
                ..Packet::default()
            }; PACKETS];
            if let Err(error) = self.usb.call(SUBMIT, request) {
                self.free(request);
                return Err(error);
            }
        }
        self.pending.insert(request);
        Ok(())
    }

    /// # Safety
    /// As for `submit`. It must not be used afterwards.
    unsafe fn free(&self, request: *mut Request) {
        unsafe {
            let request = Box::from_raw(request);
            let length = self.packet * PACKETS;
            let buffer = std::ptr::slice_from_raw_parts_mut(request.buffer.cast::<u8>(), length);
            drop(Box::from_raw(buffer));
        }
    }

    /// Waits a moment for data. Hands over every packet, or `None` for one that got
    /// lost. Returns now and then even if there is always more.
    fn receive(&mut self, mut take: impl FnMut(Option<&[u8]>)) -> io::Result<()> {
        self.wait()?;
        for _ in 0..TRANSFERS {
            let Some(request) = self.reap()? else { break };
            // SAFETY: the kernel gave it back, so nobody else uses it. A packet lies
            // where it would if all of them were full.
            unsafe {
                let (start, details) = ((*request).buffer.cast::<u8>(), (*request).details);
                for (i, packet) in details.iter().enumerate() {
                    let length = (packet.received as usize).min(self.packet);
                    let data = std::slice::from_raw_parts(start.add(i * self.packet), length);
                    take((packet.status == 0).then_some(data));
                }
                self.submit(request)?;
            }
        }
        Ok(())
    }

    /// Until there is something to reap, but not for long.
    fn wait(&self) -> io::Result<()> {
        let mut file = libc::pollfd {
            fd: self.usb.0,
            events: libc::POLLOUT,
            revents: 0,
        };
        // SAFETY: the kernel only writes to `file`.
        if unsafe { libc::poll(&mut file, 1, PAUSE_MS) } < 0 {
            let error = Error::last_os_error();
            if error.kind() != ErrorKind::Interrupted {
                return Err(error);
            }
        }
        Ok(())
    }

    /// Takes back a request that is done, if there is one.
    fn reap(&mut self) -> io::Result<Option<*mut Request>> {
        let mut request: *mut Request = null_mut();
        // SAFETY: the kernel writes where the request is that it was given.
        match unsafe { self.usb.call(REAP_NOW, &mut request) } {
            Ok(_) => {
                self.pending.remove(&request);
                Ok(Some(request))
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl Drop for Transfers<'_> {
    fn drop(&mut self) {
        for &request in &self.pending {
            // SAFETY: the kernel only compares where it is. This fails for those that
            // are done.
            let _ = unsafe { self.usb.call(DISCARD, request) };
        }
        let end = Instant::now() + Duration::from_secs(1);
        while !self.pending.is_empty() && Instant::now() < end {
            match self.reap() {
                // SAFETY: the kernel gave it back.
                Ok(Some(request)) => unsafe { self.free(request) },
                Ok(None) => {
                    let _ = self.wait();
                }
                Err(_) => break,
            }
        }
        // Any that are left are never freed: the kernel may still write to them.
    }
}
