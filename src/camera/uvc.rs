//! What a USB camera says about itself, and how its pictures arrive. This is the
//! part of USB's rules for video (UVC) that thermal cameras need. macOS and Windows
//! know it by themselves; Android leaves it to the app.

use crate::model::LARGEST;
use crate::temperatures::Size;

const VIDEO: u8 = 14;
const STREAMING: u8 = 2;

const CONFIGURATION: u8 = 2;
const INTERFACE: u8 = 4;
const ENDPOINT: u8 = 5;
/// Descriptors that only video devices have.
const VIDEO_INTERFACE: u8 = 0x24;

/// The part of a camera that sends pictures.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stream {
    pub interface: u8,
    /// Pictures with two bytes per pixel.
    pub formats: Vec<Format>,
    /// Ways to send them, each with room for a different amount of data.
    pub lanes: Vec<Lane>,
    /// How many bytes it takes to ask for a picture.
    request: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Format {
    pub size: Size,
    format: u8,
    frame: u8,
    /// Time from one picture to the next, in units of 100 ns.
    interval: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lane {
    pub alternate: u8,
    pub endpoint: u8,
    /// The most bytes that come at once.
    pub packet: usize,
}

impl Stream {
    /// Reads the descriptors of a device. `None` if it is no camera that sends
    /// pictures this app can use.
    pub fn find(descriptors: &[u8]) -> Option<Self> {
        let mut streams: Vec<Self> = Vec::new();
        // The interface that the descriptors are about at the moment.
        let (mut kind, mut alternate, mut at) = ((0, 0), 0, 0);
        let (mut version, mut format, mut is_configured) = (0, None, false);
        for part in parts(descriptors) {
            match *part {
                // Another configuration would use the same numbers for other things.
                [_, CONFIGURATION, ..] if is_configured => break,
                [_, CONFIGURATION, ..] => is_configured = true,
                [_, INTERFACE, interface, setting, _, class, subclass, ..] => {
                    (kind, alternate, format) = ((class, subclass), setting, None);
                    if kind == (VIDEO, STREAMING) {
                        let known = streams.iter().position(|s| s.interface == interface);
                        at = known.unwrap_or(streams.len());
                        if known.is_none() {
                            streams.push(Self {
                                interface,
                                request: match version {
                                    0..0x110 => 26,
                                    0x110..0x150 => 34,
                                    _ => 48,
                                },
                                ..Self::default()
                            });
                        }
                    }
                }
                // The first descriptor of the controls says which rules it follows.
                [_, VIDEO_INTERFACE, 1, low, high, ..] if kind == (VIDEO, 1) => {
                    version = u16::from_le_bytes([low, high]);
                }
                _ if kind != (VIDEO, STREAMING) => {}
                [_, VIDEO_INTERFACE, 5, frame, ..] => {
                    let found = format.and_then(|format| Format::read(part, format, frame));
                    if let (Some(stream), Some(found)) = (streams.get_mut(at), found) {
                        stream.formats.push(found);
                    }
                }
                // Uncompressed pictures. Only they have frames of the kind above.
                [_, VIDEO_INTERFACE, 4, index, ..] => {
                    format = (part.get(5..9) == Some(b"YUY2")).then_some(index);
                }
                // Only those that send at a steady pace: 1 in the lowest two bits.
                [_, ENDPOINT, endpoint, how, low, high, ..]
                    if endpoint & 0x80 != 0 && how & 3 == 1 =>
                {
                    let size = usize::from(u16::from_le_bytes([low, high]));
                    // Up to three packets can come at once. Four is not allowed.
                    let more = size >> 11 & 3;
                    let packet = (size & 0x7ff) * (1 + more);
                    let stream = streams.get_mut(at);
                    if let Some(stream) = stream.filter(|_| packet > 0 && more < 3) {
                        stream.lanes.push(Lane {
                            alternate,
                            endpoint,
                            packet,
                        });
                    }
                }
                _ => {}
            }
        }
        let is_usable = |s: &Self| !s.formats.is_empty() && !s.lanes.is_empty();
        streams.into_iter().find(is_usable)
    }

    /// What to send to the camera to ask for these pictures.
    pub fn request(&self, format: Format) -> Vec<u8> {
        let mut request = vec![0; self.request];
        // The time between pictures should stay as it is.
        request[0] = 1;
        request[2] = format.format;
        request[3] = format.frame;
        request[4..8].copy_from_slice(&format.interval.to_le_bytes());
        request
    }

    /// Whether the camera's answer is about pictures of another size. Some cameras
    /// answer with numbers that mean nothing, and still send what they were asked for.
    pub fn is_refused(&self, format: Format, answer: &[u8]) -> bool {
        let is_answered = |other: &&Format| answer.get(2..4) == Some(&[other.format, other.frame]);
        let answered = self.formats.iter().find(is_answered);
        answered.is_some_and(|answered| answered.size != format.size)
    }

    /// The narrowest lane that is wide enough for what the camera answered.
    pub fn lane(&self, answer: &[u8]) -> Option<Lane> {
        let needed = answer.get(22..26)?.try_into().ok()?;
        let needed = u32::from_le_bytes(needed) as usize;
        let lanes = || self.lanes.iter().copied();
        // Nothing needed makes no sense, so then the widest is the safest.
        let enough = lanes().filter(|lane| needed > 0 && lane.packet >= needed);
        let narrowest = enough.min_by_key(|lane| lane.packet);
        narrowest.or_else(|| lanes().max_by_key(|lane| lane.packet))
    }
}

impl Format {
    fn read(part: &[u8], format: u8, frame: u8) -> Option<Self> {
        let number = |at: usize| Some(u16::from_le_bytes(part.get(at..at + 2)?.try_into().ok()?));
        let (columns, rows) = (number(5)?.into(), number(7)?.into());
        let interval = u32::from_le_bytes(part.get(21..25)?.try_into().ok()?);
        let is_possible = |side| (1..=LARGEST).contains(&side);
        (is_possible(columns) && is_possible(rows)).then(|| Self {
            size: Size::new(columns, rows),
            format,
            frame,
            interval,
        })
    }
}

/// Every descriptor starts with its length and its kind.
fn parts(mut rest: &[u8]) -> impl Iterator<Item = &[u8]> {
    std::iter::from_fn(move || {
        let length = usize::from(*rest.first()?);
        let part = rest.get(..length).filter(|part| part.len() >= 2)?;
        rest = &rest[length..];
        Some(part)
    })
}

/// Puts pictures together from the packets they arrive in.
pub struct Assembler {
    picture: Vec<u8>,
    /// In bytes.
    size: usize,
    /// Changes with every picture.
    toggle: Option<u8>,
    is_damaged: bool,
}

const TOGGLE: u8 = 1;
const END: u8 = 2;
const ERROR: u8 = 0x40;

impl Assembler {
    /// The first picture is usually cut off, but its size gives that away.
    pub fn new(size: Size) -> Self {
        let size = size.pixels() * 2;
        Self {
            picture: Vec::with_capacity(size),
            size,
            toggle: None,
            is_damaged: false,
        }
    }

    /// Takes the next packet, and hands over the picture that it finishes. Pictures
    /// with something missing are left out: their rows would be in the wrong place.
    pub fn add(&mut self, packet: &[u8], mut receive: impl FnMut(&[u8])) {
        // Most cameras also send packets with nothing in them.
        let [length, flags, ..] = *packet else { return };
        let Some(data) = packet.get(usize::from(length)..).filter(|_| length >= 2) else {
            self.miss();
            return;
        };
        let toggle = flags & TOGGLE;
        // A camera need not mark the end of a picture. Then the next one shows it.
        if self.toggle.replace(toggle) != Some(toggle) {
            self.finish(&mut receive);
        }
        self.is_damaged |= flags & ERROR != 0 || self.picture.len() + data.len() > self.size;
        if !self.is_damaged {
            self.picture.extend_from_slice(data);
        }
        if flags & END != 0 {
            self.finish(&mut receive);
        }
    }

    /// A packet got lost. A picture that is whole or has not begun loses nothing
    /// by that: if the packet was part of the next one, that one stays too short.
    pub fn miss(&mut self) {
        self.is_damaged |= (1..self.size).contains(&self.picture.len());
    }

    fn finish(&mut self, receive: &mut impl FnMut(&[u8])) {
        if !self.is_damaged && self.picture.len() == self.size {
            receive(&self.picture);
        }
        self.picture.clear();
        self.is_damaged = false;
    }
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::*;

    const HT_203H: &[u8] = include_bytes!("../../tests/ht-203h.usb");

    fn found() -> Stream {
        Stream::find(HT_203H).expect("the HT-203H is a camera")
    }

    /// What a camera answers when it needs this much room at once.
    fn answer(needed: u32) -> Vec<u8> {
        let mut answer = vec![0; 26];
        answer[22..26].copy_from_slice(&needed.to_le_bytes());
        answer
    }

    /// The real descriptors, with these bytes replaced where they first come.
    fn changed(from: &[u8], to: &[u8]) -> Vec<u8> {
        let mut descriptors = HT_203H.to_vec();
        let at = descriptors.windows(from.len()).position(|w| w == from);
        let at = at.expect("the bytes to replace");
        descriptors[at..at + to.len()].copy_from_slice(to);
        descriptors
    }

    #[test]
    fn the_descriptors_of_the_ht_203h_are_understood() {
        let stream = found();
        assert_eq!(stream.interface, 1);
        let sizes: Vec<Size> = stream.formats.iter().map(|f| f.size).collect();
        assert_eq!(sizes, [Size::new(256, 192), Size::new(256, 384)]);
        assert!(stream.formats.iter().all(|f| f.interval == 400_000));
        let lanes: Vec<_> = stream
            .lanes
            .iter()
            .map(|l| (l.alternate, l.packet))
            .collect();
        let packets = [128, 512, 1024, 1536, 2048, 2688, 3072];
        assert_eq!(lanes, (1..).zip(packets).collect::<Vec<_>>());
        assert!(stream.lanes.iter().all(|l| l.endpoint == 0x81));
    }

    #[test]
    fn the_request_names_the_format_and_is_as_long_as_the_version_wants() {
        let stream = found();
        let request = stream.request(stream.formats[1]);
        assert_eq!(request.len(), 26);
        assert_eq!(request[..8], [1, 0, 1, 2, 0x80, 0x1a, 6, 0]);
        for (version, length) in [([0x10, 1], 34), ([0x50, 1], 48)] {
            let newer = changed(&[0x24, 1, 0, 1], &[0x24, 1, version[0], version[1]]);
            let stream = Stream::find(&newer).expect("still a camera");
            assert_eq!(stream.request(stream.formats[0]).len(), length);
        }
    }

    #[test]
    fn an_answer_about_other_pictures_is_noticed() {
        let mut stream = found();
        let (format, other) = (stream.formats[0], stream.formats[1]);
        assert!(!stream.is_refused(format, &stream.request(format)));
        assert!(stream.is_refused(format, &stream.request(other)));
        let mut answer = stream.request(format);
        answer[2..4].fill(0);
        assert!(!stream.is_refused(format, &answer));
        assert!(!stream.is_refused(format, &answer[..3]));
        // The same size under another number is as good.
        stream.formats[1].size = format.size;
        assert!(!stream.is_refused(format, &stream.request(other)));
    }

    #[test]
    fn the_narrowest_lane_that_is_wide_enough_is_chosen() {
        let stream = found();
        let chosen = |needed| stream.lane(&answer(needed)).map(|lane| lane.packet);
        assert_eq!(chosen(1), Some(128));
        assert_eq!(chosen(1024), Some(1024));
        assert_eq!(chosen(1025), Some(1536));
        assert_eq!(chosen(100_000), Some(3072));
        assert_eq!(chosen(0), Some(3072));
        assert_eq!(stream.lane(&answer(1)[..25]), None);
    }

    #[test]
    fn what_is_no_usable_camera_is_not_found() {
        assert_eq!(Stream::find(&[]), None);
        assert_eq!(Stream::find(&HT_203H[..18]), None);
        assert_eq!(Stream::find(&changed(b"YUY2", b"NV12")), None);
        assert_eq!(Stream::find(&[0, 0, 0]), None);
    }

    #[test]
    fn a_format_larger_than_the_app_takes_is_left_out() {
        let larger = changed(&[0, 1, 0xc0, 0, 0, 0], &[1, 0x10, 0xc0, 0, 0, 0]);
        let sizes = Stream::find(&larger).map(|s| s.formats.len());
        assert_eq!(sizes, Some(1));
    }

    #[test]
    fn a_second_streaming_interface_is_used_when_the_first_has_nothing_usable() {
        // An interface 3 that has no formats, ahead of the real one.
        let mut descriptors = vec![9, INTERFACE, 3, 0, 0, VIDEO, STREAMING, 0, 0];
        descriptors.extend_from_slice(&HT_203H[18 + 9..]);
        assert_eq!(Stream::find(&descriptors).map(|s| s.interface), Some(1));
    }

    #[test]
    fn descriptors_that_are_cut_off_anywhere_do_no_harm() {
        for end in 0..HT_203H.len() {
            let stream = Stream::find(&HT_203H[..end]);
            assert!(stream.is_none_or(|s| !s.formats.is_empty() && !s.lanes.is_empty()));
        }
    }

    /// The packets of one picture, none of them without data.
    fn packets(picture: &[u8], toggle: u8, part: usize, header: u8, marked: bool) -> Vec<Vec<u8>> {
        let count = picture.len().div_ceil(part);
        let parts = picture.chunks(part).enumerate();
        parts
            .map(|(at, data)| {
                let end = if marked && at + 1 == count { END } else { 0 };
                let mut packet = vec![0; usize::from(header)];
                packet[..2].copy_from_slice(&[header, toggle | end]);
                packet.extend_from_slice(data);
                packet
            })
            .collect()
    }

    const SIZE: Size = Size {
        columns: 16,
        rows: 8,
    };

    fn picture() -> impl Strategy<Value = Vec<u8>> {
        vec(any::<u8>(), SIZE.pixels() * 2)
    }

    #[derive(Clone, Copy, Debug)]
    enum Fate {
        Lost,
        Damaged,
        Flagged,
    }

    proptest! {
        #[test]
        fn random_bytes_never_cause_a_panic(
            descriptors in vec(any::<u8>(), 0..600),
            changes in vec((0..HT_203H.len(), any::<u8>()), 0..8),
            incoming in vec(vec(any::<u8>(), 0..80), 0..40),
        ) {
            Stream::find(&descriptors);
            let mut changed = HT_203H.to_vec();
            for (at, byte) in changes {
                changed[at] = byte;
            }
            if let Some(stream) = Stream::find(&changed) {
                stream.lane(&descriptors);
                stream.request(stream.formats[0]);
            }
            let mut assembler = Assembler::new(Size::new(4, 4));
            for packet in incoming {
                assembler.add(&packet, |picture| assert_eq!(picture.len(), 32));
                if packet.len() % 7 == 0 {
                    assembler.miss();
                }
            }
        }

        #[test]
        fn pictures_arrive_unchanged_however_they_are_split(
            pictures in vec((picture(), 1..300_usize, 2..13_u8, any::<bool>()), 1..5),
        ) {
            let mut assembler = Assembler::new(SIZE);
            let mut received = Vec::new();
            let mut toggle = 0;
            for (picture, part, header, marked) in &pictures {
                for packet in packets(picture, toggle, *part, *header, *marked) {
                    assembler.add(&packet, |p| received.push(p.to_vec()));
                    assembler.add(&[], |_| panic!("nothing came"));
                }
                toggle ^= TOGGLE;
            }
            // The start of one more shows where an unmarked picture ended.
            assembler.add(&[2, toggle], |p| received.push(p.to_vec()));
            let sent: Vec<_> = pictures.into_iter().map(|p| p.0).collect();
            prop_assert_eq!(received, sent);
        }

        #[test]
        fn a_packet_that_goes_wrong_costs_only_its_own_picture(
            pictures in vec((picture(), 1..129_usize, any::<bool>()), 2..6),
            hit in any::<prop::sample::Index>(),
            fate in prop_oneof![Just(Fate::Lost), Just(Fate::Damaged), Just(Fate::Flagged)],
        ) {
            let mut all = Vec::new();
            let mut toggle = 0;
            for (at, (picture, part, marked)) in pictures.iter().enumerate() {
                let split = packets(picture, toggle, *part, 2, *marked);
                all.extend(split.into_iter().map(|packet| (at, packet)));
                toggle ^= TOGGLE;
            }
            let hit = hit.index(all.len());
            let spoiled = all[hit].0;
            let mut assembler = Assembler::new(SIZE);
            let mut received = Vec::new();
            for (at, (_, mut packet)) in all.into_iter().enumerate() {
                if at == hit {
                    match fate {
                        Fate::Lost => {
                            assembler.miss();
                            continue;
                        }
                        Fate::Damaged => packet[0] = 1,
                        Fate::Flagged => packet[1] |= ERROR,
                    }
                }
                assembler.add(&packet, |p| received.push(p.to_vec()));
            }
            assembler.add(&[2, toggle], |p| received.push(p.to_vec()));
            let mut expected: Vec<_> = pictures.into_iter().map(|p| p.0).collect();
            expected.remove(spoiled);
            prop_assert_eq!(received, expected);
        }
    }
}
