# Thermal Picker

A desktop app for macOS and Windows 11 that shows the temperature of any pixel
in a photo from an HTi HT-203H thermal camera. Open photos saved by the camera's
phone app, or plug the camera into the computer and take one.

## Use it

Drop a photo on the window, choose **Open photo**, or copy a photo and choose
**Paste**.

- Move the pointer over the photo to read temperatures as you go.
- Click to keep a spot. Click as many as you like, and drag a spot to move it.
  Arrow keys move the last one you clicked by one pixel, or by ten with Shift.
  Delete removes it.
- Shift-click a second spot to compare the two. A dotted line joins them, with
  the temperature difference and the gradient. Select more spots to compare
  every pair.
- Drag across the photo to draw a box. The app marks the highest and lowest
  temperature inside it and works out the average. Draw more boxes to compare
  them side by side. Drag inside a box to move it, or drag a corner to resize it.
- **Printed on the photo** shows the temperatures the app read from the photo.
  If one is wrong or missing, type the right number.
- **°F** and **°C** at the top change the unit of all readings.

Make the window narrow and the readings move below the photo.

### Take a photo

Plug the camera into the computer and choose **Take photo**. The camera needs
about 20 seconds to calibrate itself. The button works once the temperatures can
be trusted. After a photo the camera stays on for five minutes, so the next one
needs no waiting.

Photos are saved in **Pictures > Thermal Picker**. They hold the temperature of
every pixel, so nothing has to be estimated. Other programs show them as normal
pictures, but editing one or sending it through a messaging app removes the
temperatures.

The first time, macOS asks whether the app may use the camera. To change the
answer, open **System Settings > Privacy & Security > Camera**. On Windows, camera
access for desktop apps is under **Settings > Privacy & security > Camera**.

### Save your work

Spots, boxes and corrected numbers are saved as you go. Open the same photo again
and they are back, even if you renamed or moved it. The photo is not changed.

**Export** saves two files side by side: the photo with everything drawn on it
(PNG), and a table of the readings that opens in Excel or Numbers (CSV). The
table compares the spots that are selected when you export.

### Opening the app the first time

The apps are not signed by a registered developer. Windows may show "Windows
protected your PC" the first time: choose **More info**, then **Run anyway**. A
Mac other than the one that built the app may need **System Settings > Privacy &
Security > Open Anyway**. The "N" editions of Windows also need Microsoft's free
Media Feature Pack.

## Which phone photos work

- White hot and black hot photos. Colour palettes are not supported yet.
- The red hottest mark and green coldest mark must be on the photo. The white
  centre mark is optional, but without it the readings cannot be checked.
- The whole photo, not a crop or a screenshot.

## How accurate it is

**Photos taken with the app** hold what the camera itself reports. After
calibrating, its readings of a still scene stayed within about 0.5 °F for half a
minute. Whether they are the same as in the phone app has not been compared.

**Photos from the phone** seem to hold no temperatures except the printed ones,
so every other reading is an estimate from the brightness. To see how good these
are, 59 photos were made in the phone app's style from a recording of the camera,
so that the real temperature of every pixel was known:

- Usually half of all pixels were within 0.4 °F, and nine in ten within 2 °F.
- An object much hotter than the rest is pure white in the photo, however hot it
  is. The app notices this and uses the centre temperature instead. Half of all
  pixels were then within 0.5 to 3.6 °F. Pure white pixels read as "≥".
- That fails if the centre is about as cold as the coldest spot, or its number
  cannot be read. Readings can then be more than 10 °F too high, and the app says
  so. Aim the centre at something in between, or take the photo with this app.

The app checks each phone photo by working out the centre temperature and
comparing it with the printed one. It warns you when they differ by more than
2 °F (1.1 °C). On the one real phone photo tried so far, both were 85.1 °F.

Beside sharp edges the photo looks sharpened, so pixels right at the edge read
about 1 °F too cold or too hot in phone photos.

The gradient is the temperature difference divided by the distance in sensor
pixels. The photo does not say how far apart two pixels are in real life, so the
app cannot give degrees per inch or centimetre.

## How it works

Phone photos:

1. **Marks.** The phone app draws a cross inside four corner brackets: green on
   the coldest pixel, red on the hottest and white in the centre. `src/marks.rs`
   looks for those shapes.
2. **Numbers.** Each mark has its temperature printed below it, or above it near
   the bottom edge. `src/label.rs` compares every character with pictures of the
   phone's font.
3. **Scale.** Brightness rises evenly with temperature. The coldest and hottest
   marks give two brightnesses with known temperatures, and `src/thermal.rs`
   draws a straight line between them. If one end is pure white or black, the
   centre mark takes its place.
4. **Pixels.** The sensor has 256 x 192 pixels and photos are saved five times
   larger, so a reading is the average of one 5 x 5 block. Pixels under a mark
   or number read as "covered", except the marked pixels themselves: their
   temperature is printed. A box leaves covered pixels out.

The camera: to the computer it is a webcam with a 256 x 384 picture. The top half
is the picture and the bottom half holds the temperatures, in steps of 1/64 K.
`src/camera.rs` reads both. After it starts, the camera closes its shutter three
times to calibrate itself, and repeats the same frame meanwhile. Before the third
time its temperatures are up to 25 °F off, so the app waits for that.

`src/camera_photo.rs` stores the temperatures in an extra block of the PNG file.

## Develop

Needs Rust 1.92 or newer. `src/app.rs` holds what is open and what the app can
do with it. `src/app/layout.rs` and `src/panel.rs` lay out the window, with colours
and fonts from `src/theme.rs` and buttons and cards from `src/widgets.rs`.

    cargo run --release            # start the app
    .claude/verify.sh              # formatting, lints and tests
    cargo test --test camera -- --ignored --nocapture    # needs the camera
    tools/package.sh mac           # dist/Thermal Picker.app
    tools/package.sh windows       # dist/Thermal Picker.exe

Building for Windows from a Mac also needs `brew install mingw-w64` and
`rustup target add x86_64-pc-windows-gnu`.

`tools/make_assets.py` draws the digit pictures and the test photos.
`tools/make_icon.py` draws the icon. Real photos go in `samples/`, which stays
out of version control.
