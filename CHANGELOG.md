# Changes

## 0.9.0

The first download for Android, which can also take photos with the camera plugged into
the phone.

- **Take photo** on Android, with the camera over USB. The photo is saved in
  Pictures/Thermal Picker.
- **Share original** on phones sends the photo's own file, with its temperatures. An
  export has only your readings.
- Phones held sideways show a larger picture while you aim, and everything fits.
- After the camera was off for a few seconds, the app could say it was ready while the
  temperatures were still about 6 °F too low. Now it waits until they are right, which can
  take over a minute. This was wrong on computers too.
- A photo without a temperature scale says "no scale yet" instead of "?", and what to do
  about it.
- For photos from HTi's app without marks, the app says how to get the marks.

The Android app is new. It has been tried only on a virtual phone that got the pictures
of a real HT-203H through a Mac, not yet on a real phone. If it does not work on yours,
please [say so](https://github.com/gothicpixie/thermal-picker/issues).

## 0.8.0

Has a settings page, and can tell you when there is a newer version.

- Check for updates in the settings, which open with the gear at the top. The app shows
  what changed and opens the download page.
- Let the app check each time it opens, if you like. This is off until you switch it on,
  and the app does not go online without it unless you choose to check.
- Choose °F or °C once for every photo.

Only the latest version number is asked for, from GitHub. Your photos and readings stay on
your computer.

The HT-203H is still the only real camera the app was plugged into. If yours is another one,
please [tell us how it
does](https://github.com/gothicpixie/thermal-picker/issues/new/choose).

Get the file ending in `mac` for a Mac with an Apple or Intel processor, or the
one ending in `windows` for a PC. The
[README](https://github.com/gothicpixie/thermal-picker#install-it) says how to install
it.

## 0.7.0

Shows small differences in temperature that were hard to see before.

- Photos from handheld cameras show more. A cold sky no longer turns everything else
  white.
- Set the brightness yourself: choose which temperatures are black and white, to see small
  differences between them. This works for photos taken with the app and photos from
  handheld cameras. The readings stay the same.

Real photos from three FLIR cameras were within 0.9 °F (0.5 °C) of the temperatures printed
on them. The HT-203H is still the only real camera the app was plugged into. If yours is
another one, please [tell us how it
does](https://github.com/gothicpixie/thermal-picker/issues/new/choose).

Get the file ending in `mac` for a Mac with an Apple or Intel processor, or the
one ending in `windows` for a PC. The
[README](https://github.com/gothicpixie/thermal-picker#install-it) says how to install
it.

## 0.6.0

Works with more cameras, and opens photos from handheld ones.

- Use other thermal cameras that the computer sees as a webcam. The app works out what
  they send. One temperature you know confirms it, or two if the camera's numbers are
  not in degrees. It then remembers the camera.
- Open photos from handheld cameras made by FLIR, Fluke, HTi and InfiRay, with the
  temperature the camera measured for every pixel.
- Open white hot and black hot photos of any shape from other apps, and read them with
  two temperatures you know.
- The app can be built for Android, to read photos. There is no download yet.
- A thermal camera is found even if another webcam is broken or in use on Windows.

The HT-203H is still the only real camera this was tried with. Other cameras and
photos from handheld cameras were tested with made-up ones, so please [tell us how yours
does](https://github.com/gothicpixie/thermal-picker/issues/new/choose).

Photos taken with an HT-203H still open in version 0.5.0. Those from other cameras
need this version.

Get the file ending in `mac` for a Mac with an Apple or Intel processor, or the
one ending in `windows` for a PC. The
[README](https://github.com/gothicpixie/thermal-picker#install-it) says how to install
it.

## 0.5.0

The first public version, for macOS and Windows 11.

- Open white hot and black hot photos from the HTi HT-203H's phone app and read
  the temperature of any pixel.
- Plug the camera into the computer and take photos that hold the measured
  temperature of every pixel.
- Compare spots, with the difference and gradient between them, and find the
  highest, lowest and average temperature in boxes.
- Export the marked-up photo with a table of its readings.

Get the file ending in `mac` for a Mac with an Apple or Intel processor, or the
one ending in `windows` for a PC. The
[README](https://github.com/gothicpixie/thermal-picker#install-it) says what to do
if the system does not want to open it.

The iPhone and iPad version has to be built from source. It has been tried only in
Apple's simulator.
