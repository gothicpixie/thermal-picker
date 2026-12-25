# How it works, and how accurate it is

Thermal Picker reads four kinds of photos. Those it takes itself and those from many
handheld cameras hold the temperature of every pixel. Those saved by HTi's phone app
seem to hold no temperatures except the ones printed on them, so the app works
the rest out from the brightness. For grey photos from other apps, someone has to
type two temperatures first.

## Photos from the phone app

1. **Marks.** The phone app draws a cross inside four corner brackets: green on
   the coldest pixel, red on the hottest and white in the centre.
   [`src/marks.rs`](../src/marks.rs) looks for those shapes.
2. **Numbers.** Each mark has its temperature printed below it, or above it near
   the bottom edge. [`src/label.rs`](../src/label.rs) compares every character
   with pictures of digits.
3. **Scale.** Brightness rises evenly with temperature. The coldest and hottest
   marks give two brightnesses with known temperatures, and
   [`src/thermal.rs`](../src/thermal.rs) draws a straight line between them. If
   one end is pure white or black, the centre mark takes its place.
4. **Pixels.** The sensor has 256 x 192 pixels and photos are saved five times
   larger, so a reading is the average of one 5 x 5 block. Pixels under a mark
   or number read as "covered", except the marked pixels themselves: their
   temperature is printed. A box leaves covered pixels out.

### Accuracy

To see how good these estimates are, 59 photos were made in the phone app's style
from a recording of the camera, so that the real temperature of every pixel was
known:

- Usually half of all pixels were within 0.4 °F, and nine in ten within 2 °F.
- An object much hotter than the rest is pure white in the photo, however hot it
  is. The app notices this and uses the centre temperature instead. Half of all
  pixels were then within 0.5 to 3.6 °F. Pure white pixels read as "≥".
- That fails if the centre is about as cold as the coldest spot, or its number
  cannot be read. Readings can then be more than 10 °F too high, and the app says
  so. Aim the centre at something in between, or take the photo with Thermal
  Picker.

The app checks each phone photo by working out the centre temperature and
comparing it with the printed one. It warns when they differ by more than 2 °F
(1.1 °C). Only one real phone photo has been tried so far. Its centre was printed
as 85.1 °F and worked out to 85.1 °F.

Beside sharp edges the photo looks sharpened, so pixels right at the edge read
about 1 °F too cold or too hot.

## Photos taken with Thermal Picker

To the computer, the camera is a webcam with a 256 x 384 picture. The top half is
what it shows and the bottom half holds the temperatures, in steps of 1/64 K.
[`src/camera.rs`](../src/camera.rs) reads both.

Android does not offer such a camera to apps, so there the app reads it over USB by itself
([`src/camera/android.rs`](../src/camera/android.rs) and
[`src/camera/uvc.rs`](../src/camera/uvc.rs)). That works only with cameras that send at a
steady pace, which USB calls isochronous.

After it starts, the camera closes its shutter three times to calibrate itself,
and repeats the same frame meanwhile. Before the third time its temperatures are
up to 25 °F off, so the app waits for that. If the camera was off for only a few seconds,
the third time comes after 40 to 80 seconds instead of 17.

[`src/camera_photo.rs`](../src/camera_photo.rs) stores the temperatures in an
extra block of the PNG file.

### Accuracy

These photos hold what the camera itself reports. After calibrating, its readings
of a still scene stayed within about 0.5 °F for half a minute. They have not been
compared with the phone app or with another thermometer.

## Photos from handheld cameras

[`src/saved_photo.rs`](../src/saved_photo.rs) reads these with
[libblackbody](https://github.com/anieuwland/blackbody/tree/main/libblackbody). HTi and
InfiRay cameras store degrees. FLIR and Fluke cameras store numbers from the sensor,
which turn into degrees with the emissivity, the distance and other values in the file.

For FLIR photos, the library assumes a window halfway between the camera and what it
looks at, so the air counts twice, each time for half of the distance. Counted once, an
object at 80 °C would read 0.2 °C colder from 2 m away, and 0.4 °C colder from 10 m.

The app draws [its own white hot picture](#the-picture) from the temperatures. The one
from the camera may have colours, text or an ordinary photo in it, and need not show the same area.
PNG and TIFF files are left out: the library takes any grey in them for temperatures.

The tests use files made by
[`tools/make_saved_photos.py`](../tools/make_saved_photos.py), which does not use the
library. All temperatures were within 0.06 °C. Fluke has used three kinds of IS2 file;
the one for the tests is like those of a Ti400.

Three real FLIR photos from the [library's
samples](https://github.com/anieuwland/blackbody/tree/main/libblackbody/thermograms)
were compared with the temperatures printed on them. Those from an E5 and a ThermaCAM
B400 matched to within 0.1 °C. In a box on the one from an SC660, the average matched
too, but the highest was 0.5 °C and the lowest 0.2 °C above the printed number. No real
photo from another maker has been tried.

Damaged files, and small ones that unpack to more than there is memory for, are turned
away. One case is left: a FLIR file made on purpose to claim a huge size.

## The picture

[`src/brightness.rs`](../src/brightness.rs) draws a white hot picture from temperatures.
If the brightness simply climbed from the coldest to the warmest, a clear sky at -50 °C
would leave a whole house nearly white. So temperatures that many pixels have get more of
the brightness than those that few have. Three limits keep the picture honest:

- Something warmer is never darker.
- A quarter of the brightness is always spread evenly, so differences between rare
  temperatures stay visible too.
- The brightness never climbs so fast that the camera's noise would stand out.

The coldest and warmest 0.5 % of all pixels are plain black and white.

This is for photos from handheld cameras, and from other cameras that send only
temperatures. The HT-203H sends a picture of its own, which is shown as it is. The files
that the app saves have a picture whose brightness climbs evenly or comes from the camera,
because other programs, and this one if the temperatures were removed, may read it.

Once someone sets black and white under **Brightness**, it climbs evenly between those
two. An export then says in its table which temperatures they are.

## Cameras the app does not know

What the app knows about a camera is a small file in
[`assets/cameras`](../assets/cameras): the size of the picture it sends, which rows
hold the temperatures, and what their numbers mean. For any other camera,
[`src/camera/recognise.rs`](../src/camera/recognise.rs) works this out from the first
pictures:

1. **Which device.** Cameras it knows come first. After those it tries webcams with
   small or unusually tall pictures, but never one that also offers large ones.
2. **Where.** The temperatures are in one half of a tall picture, or fill a small
   one. Read the right way around, they change little from one pixel to the next.
   In ordinary pictures, every second byte is a colour instead.
3. **Which unit.** Cameras send steps of 1/10, 1/16, 1/64 or 1/100 K. With only one
   of these is a normal view between -30 and 100 °C. If none fits, the numbers are
   not in degrees, and it takes two known temperatures to turn them into some.

A camera that sends the same picture in the same unit as the HT-203H is taken for
one, so the app shows that name.

Five pictures in a row have to give the same answer. It takes 300, about 12 seconds,
if the pictures are laid out like those of a camera the app knows but most of the view
would be colder than -30 °C or hotter than 100 °C in its unit. The camera may be aimed
at something unusual, or be another one. If it stays that way, the app takes the unit
that is more likely and says that it is a guess.

The answer stays a guess until someone types a temperature they know.
[`src/known.rs`](../src/known.rs) then compares: up to 4 °C apart is fine. Otherwise it
draws a straight line through two or more known temperatures that are at least 10 °C
apart, and only accepts it if it misses none of them by more than 4 °C.

This was tested with made-up cameras in many sizes, and with a recording of the
HT-203H whose edge was cut off so that the app did not know it. It found the right
rows and the right unit. No other real camera has been tried.

## Grey photos from other apps

[`src/grey_photo.rs`](../src/grey_photo.rs) leaves out everything coloured, because
that was drawn over the picture. The brightness of the rest turns into degrees with
the same straight line. That is exact only if the app that saved the photo did not
change its contrast unevenly, which a third known temperature can show. Pure white and
black read as "≥" or "≤", because it could be hotter or colder there.

## Gradients

The gradient is the temperature difference divided by the distance in sensor
pixels. A photo does not say how far apart two pixels are in real life, so the
app cannot give degrees per inch or centimetre.
