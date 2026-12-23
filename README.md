# Thermal Picker

A desktop app for macOS and Windows 11 that opens photos saved by the phone app
of an HTi HT-203H thermal camera. Click a pixel to read its temperature.

## Use it

Open the app, then drop a photo on the window, choose **Open photo**, or copy a
photo and choose **Paste**.

- Move the pointer over the photo to read temperatures as you go.
- Click to keep a spot. Click as many as you like, and drag a spot to move it.
  Arrow keys move the last one you clicked by one pixel, or by ten with Shift.
  Delete removes it.
- Shift-click a second spot to compare the two. A dotted line joins them, with
  the temperature difference and the gradient. Select more spots to compare
  every pair.
- Drag across the photo to draw a box. The app marks the highest and lowest
  temperature inside it. Draw more boxes to compare them side by side. Drag
  inside a box to move it, or drag a corner to resize it.
- **Printed on the photo** shows the temperatures the app read from the photo.
  If one is wrong or missing, type the right number.

The apps are not signed by a registered developer. Windows may show "Windows
protected your PC" the first time: choose **More info**, then **Run anyway**. A
Mac other than the one that built the app may need **System Settings > Privacy &
Security > Open Anyway**.

## Which photos work

- White hot and black hot photos. Colour palettes are not supported yet.
- The red hottest mark and green coldest mark must be on the photo. The white
  centre mark is optional, but without it the readings cannot be checked.
- The whole photo, not a crop or a screenshot.

## How accurate it is

The photos appear to hold no temperature data beyond the numbers printed on
them, so every other reading is an estimate. The app checks itself on each photo:
it works out the centre temperature and compares it with the printed one. It
warns you when they differ by more than 2 °F (1.1 °C).

So far this has been tried on one real photo, where the centre was printed as
85.1 °F and worked out to 85.1 °F. All other tests use drawn photos.

Beside sharp edges, such as a warm object against a cold wall, the photo looks
sharpened: pixels right at the edge are about 1 °F too cold or too hot. A box
that includes such an edge often finds its highest or lowest temperature there.

The gradient is the temperature difference divided by the distance in sensor
pixels. The photo does not say how far apart two pixels are in real life, so the
app cannot give degrees per inch or centimetre.

## How it works

1. **Marks.** The phone app draws a cross inside four corner brackets: green on
   the coldest pixel, red on the hottest and white in the centre. `src/marks.rs`
   looks for those shapes.
2. **Numbers.** Each mark has its temperature printed below it, or above it near
   the bottom edge. `src/label.rs` compares every character with pictures of the
   phone's font.
3. **Scale.** Brightness rises evenly with temperature. The coldest and hottest
   marks give two brightnesses with known temperatures, and `src/thermal.rs`
   draws a straight line between them.
4. **Pixels.** The sensor has 256 x 192 pixels and photos are saved five times
   larger, so a reading is the average of one 5 x 5 block. Pixels under a mark
   or number read as "covered", except the marked pixels themselves: their
   temperature is printed. A box leaves covered pixels out.

## Develop

Needs Rust 1.92 or newer.

    cargo run --release            # start the app
    .claude/verify.sh              # formatting, lints and tests
    tools/package.sh mac           # dist/Thermal Picker.app
    tools/package.sh windows       # dist/Thermal Picker.exe

Building for Windows from a Mac also needs `brew install mingw-w64` and
`rustup target add x86_64-pc-windows-gnu`.

`tools/make_assets.py` draws the digit pictures and the test photos.
`tools/make_icon.py` draws the icon. Real photos go in `samples/`, which stays
out of version control.
