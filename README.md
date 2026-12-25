![A steaming mug, a sleeping cat and a glass of ice water, seen as heat](docs/images/banner.png)

Thermal Picker shows the temperature of any pixel in a thermal photo. It was made for
the **HTi HT-203H**: open photos saved by the camera's phone app, or plug the camera
into your Mac or Windows 11 PC and take one. It also opens
[photos from handheld cameras](#photos-from-handheld-cameras) and can
[get to know other cameras](#other-cameras).

**[Download](https://github.com/gothicpixie/thermal-picker/releases/latest)** ·
[Use it](#use-it) · [Accuracy](#can-i-trust-the-numbers) ·
[Other cameras](#other-cameras) · [Phones](#phones-and-tablets) ·
[Contribute](CONTRIBUTING.md)

![Two spots joined by a dotted line with the temperature difference, and two boxes with their highest, lowest and average temperature](docs/images/desktop.png)

- **Spots.** Click a pixel to read it. Pick two and see the difference and gradient
  between them.
- **Boxes.** Drag across an area for its highest, lowest and average temperature.
- **Camera.** Take photos that hold the measured temperature of every pixel.
- **Export.** Save the marked-up photo and a table for Excel or Numbers.

Everything happens on your computer or phone, and your photos and readings stay there.
The app only goes online to [look for updates](#settings-and-updates), and only if you
want it to.

## Install it

1. Get the file for your system from the
   [latest release](https://github.com/gothicpixie/thermal-picker/releases/latest).
2. **Mac:** open it and move Thermal Picker to Applications. **Windows:** right-click
   the ZIP file, choose **Extract All**, and open Thermal Picker in the new folder.
   **Android:** open the APK file on the phone.
3. The first time, a Mac asks if you want to open an app from the internet: choose
   **Open**. Windows may say it protected your PC, because the Windows app is not
   signed: choose **More info**, then **Run anyway**. Android asks you to allow installing
   apps from your browser or file manager.

It needs macOS 11 or newer, Windows 11, or Android 11 or newer. The "N" editions of
Windows also need Microsoft's free Media Feature Pack to use the camera.

No camera at hand? Try it with the [demo photo](docs/demo-photo.jpg).

## Use it

Drop a photo on the window, choose **Open photo**, or copy a photo and choose
**Paste**.

| To | Do this |
| --- | --- |
| Read a pixel | Point at it. Click to keep a spot there. |
| Move a spot | Drag it. Arrow keys move the last one by a pixel, or by ten with Shift. |
| Compare spots | Shift-click a second spot, and more to compare every pair. |
| Search an area | Drag across it to draw a box. Drag the box to move it, or a corner to resize it. |
| Remove something | Choose the cross beside it. Delete removes the last spot. |
| Change the unit | Choose **°F** or **°C** at the top, or in the settings for every photo. |

**Printed on the photo** shows the temperatures the app read from the photo. If one
is wrong or missing, type the right number.

Your spots, boxes, brightness and corrections are kept. Open the same photo again and they are
back, even if you renamed or moved it. The photo itself is never changed.

### Set the brightness

If a photo holds the measured temperature of every pixel, you can choose how it is
drawn. Under **Brightness**, drag the black and the white handle closer together, or type
a temperature for each. Small differences between the two become easy to see, and
everything beyond them is plain black or white. The readings stay the same. **Back to
automatic** undoes it.

This works for photos taken with the app and those from handheld cameras. In photos from
the phone and from other apps, the brightness is where the temperatures come from, so it
cannot be changed.

### Take a photo

![The camera's picture with its highest, lowest and middle temperature, and the button that takes the photo](docs/images/camera.png)

Plug in the camera and choose **Take photo**. The camera needs about 20 seconds to
calibrate itself, and the button works once its temperatures can be trusted. The
camera then stays on for five minutes, so the next photo needs no waiting.

Photos are saved in **Pictures > Thermal Picker**. Other programs show them as normal
pictures, but editing one or sending it through a messaging app removes the
temperatures.

If the app is not allowed to use the camera, switch it on in **System Settings >
Privacy & Security > Camera** on a Mac, or **Settings > Privacy & security > Camera**
on Windows.

### Settings and updates

The gear at the top opens the settings. There you can choose °F or °C for every photo.

**Check for updates** tells you if there is a newer version and what changed. You then
get it from the download page yourself. The app can also check each time it opens, but
only if you switch that on. Either way it asks GitHub which version is the latest. Like
any website, GitHub sees your internet address. The app sends nothing about you or your
photos.

### Which phone photos work

- White hot and black hot. Colour palettes are not supported yet.
- With the red hottest mark and the green coldest mark. The white centre mark is
  optional, but without it the readings cannot be checked.
- The original photo, not a crop or a screenshot.

Without the marks, or from another app, a white hot or black hot photo needs [two
temperatures you know](#photos-from-other-apps). To get the marks in HTi's app, turn on
its point, line or box measuring tool before you take the photo: they only show while
one is on.

### Photos from handheld cameras

Many handheld cameras save the temperature of every pixel along with the picture. The
app reads it from these files:

| Camera | File |
| --- | --- |
| FLIR | JPG |
| Fluke | IS2 |
| HTi | JPG |
| InfiRay | IRG |

These files are also called radiometric images or thermograms. iPhones and iPads can
open only the JPG files.

Open the original file. Editing it, or sending it through a messaging app, usually
removes the temperatures. The app shows its own white hot picture of them, whatever
colours the camera used.

Real photos from three FLIR cameras were within 0.9 °F (0.5 °C) of the temperatures
printed on them. For the other makers, only files made for testing were tried. If your
photo does not open or looks wrong, please [tell
us](https://github.com/gothicpixie/thermal-picker/issues/new/choose).

## Can I trust the numbers?

**Photos taken with the app** hold what the camera reports. They have not been
compared with another thermometer.

**Photos from handheld cameras** hold what that camera measured, with the emissivity
and distance that were set on it.

**Photos from the phone** only have a few temperatures printed on them. The app
estimates the rest from the brightness. In 59 test photos made from a recording of
the camera, usually half of all pixels were within 0.4 °F, and nine in ten within
2 °F. A very hot object can make that worse. The app checks each photo against its
centre temperature and warns you when they disagree.

[How it works, and how accurate it is](docs/how-it-works.md) has the details. Do not
use the app for medical or safety decisions.

## Other cameras

The HTi HT-203H is the only real camera this was tried with. For others, the app works
out by itself how they send their temperatures. That was tested with made-up cameras,
so please [tell us how yours
does](https://github.com/gothicpixie/thermal-picker/issues/new?template=camera.yml).

Plug the camera in and choose **Take photo**. If the camera is new to the app, take a
photo of something whose temperature you know, such as ice water at 32 °F (0 °C). Then
click it and type that temperature under **Known temperatures**.

- If it agrees with the camera within 7 °F (4 °C), that is all.
- If not, or if the camera's numbers are not in degrees, add a second spot at least
  18 °F (10 °C) warmer or colder. The app works out the rest from the two.

The app remembers the camera, so its next photos are right from the start. **Forget**
starts over.

This only works for cameras that the computer sees as a webcam. FLIR and Seek cameras
for phones, for example, use a language of their own.

### Photos from other apps

Open a white hot or black hot photo from any other app and type the temperatures of
two spots under **Known temperatures**. A third one shows how exact the result is. The
rest is estimated from the brightness, so some apps' photos will be further off than
others.

## Phones and tablets

<img src="docs/images/phone.png" width="260" align="right" alt="The app on a phone, with two spots compared">

The app also runs on Android, iPhone and iPad, to read photos from the phone app and
from handheld cameras. For Android there is a [download](#install-it). For iPhone and iPad
you need to [build it](CONTRIBUTING.md#build-the-apps). So far it has been tried only on a
virtual phone with Android 16 and in Apple's simulator, not yet on a real one.

Tap a pixel to read it, and drag to draw a box. To compare two spots, tap the first
one again. **Export** opens the phone's share menu.

**Share original** sends the photo itself. If it was taken with this app, it has the
temperature of every pixel in it, and the app reads them on any phone or computer. Send it
as a file or by email: apps that send it as a photo usually remove the temperatures.

On Android, plug the camera into the phone, tap **Take photo** and allow the app to
use it. The photo is saved in Pictures/Thermal Picker. This is new: it has been tried
only on a virtual phone that got the pictures of a real HT-203H through a Mac, not yet
on a real phone. iPhones do not let apps use this camera over USB, so they cannot take
photos.

<br clear="right">

## Licence and credits

[MIT](LICENSE). The downloads include the licences of the packages they contain.

Photos from handheld cameras are read with
[libblackbody](https://github.com/anieuwland/blackbody/tree/main/libblackbody) by
Arthur Nieuwland (EUPL 1.2).

The banner, and the kitchen scene in the demo photo and screenshots, were made with
AI. The temperatures in them are invented.

Thermal Picker is not made or endorsed by HTi. The names of
cameras and their makers belong to their owners.
