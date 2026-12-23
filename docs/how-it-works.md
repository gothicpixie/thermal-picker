# How it works, and how accurate it is

Thermal Picker reads two kinds of photos. Those it takes itself hold the
temperature the camera measured for every pixel. Those saved by HTi's phone app
seem to hold no temperatures except the ones printed on them, so the app works
the rest out from the brightness.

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

After it starts, the camera closes its shutter three times to calibrate itself,
and repeats the same frame meanwhile. Before the third time its temperatures are
up to 25 °F off, so the app waits for that.

[`src/camera_photo.rs`](../src/camera_photo.rs) stores the temperatures in an
extra block of the PNG file.

### Accuracy

These photos hold what the camera itself reports. After calibrating, its readings
of a still scene stayed within about 0.5 °F for half a minute. They have not been
compared with the phone app or with another thermometer.

## Gradients

The gradient is the temperature difference divided by the distance in sensor
pixels. A photo does not say how far apart two pixels are in real life, so the
app cannot give degrees per inch or centimetre.
