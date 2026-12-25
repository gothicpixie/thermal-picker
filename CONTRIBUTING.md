# Contributing

## Report a problem

[Open an issue](https://github.com/gothicpixie/thermal-picker/issues/new/choose).
If a photo is read wrong, attach the original file: messaging apps and
screenshots change it. Issues are public, and a thermal photo can show people and
the inside of a home, so attach only what you are happy to share.

Report security problems privately, through **Report a vulnerability** on the
repository's **Security** tab.

## Ask for another camera

The app tries to work out by itself what a camera sends. Once you have confirmed a
temperature, it writes a small file about the camera. The camera form asks for that
file, or for what is needed if the app cannot read the camera.

To add a camera to the app, put its file in `assets/cameras`, take out the line with
`device`, set `name` to its maker and model, and list the file in `BUILT_IN` in
`src/model.rs`. A new file name is all that has to change in the code.

## Change the code

You need Rust 1.92 or newer.

    cargo run --release    # start the app
    .claude/verify.sh      # formatting, lints and tests

The app has to pass `.claude/verify.sh` on macOS and Windows, which GitHub checks
for every pull request. With the camera plugged in, this tests that too:

    cargo test --test camera -- --ignored --nocapture

| Where | What |
| --- | --- |
| `src/app.rs`, `src/app/layout.rs` | What is open, what the app can do with it, and the window |
| `src/open_photo.rs`, `src/panel.rs`, `src/view.rs` | Spots and boxes, the readings beside the photo, and drawing on it |
| `src/photo.rs`, `src/marks.rs`, `src/label.rs`, `src/thermal.rs` | Reading photos from the phone app |
| `src/saved_photo.rs` | Reading photos from handheld cameras |
| `src/camera.rs`, `src/camera/`, `src/camera_photo.rs` | The camera, and photos taken with it |
| `src/model.rs`, `assets/cameras/` | What the app knows about each camera |
| `src/numbers.rs`, `src/known.rs`, `src/grey_photo.rs` | New cameras and photos from other apps, and the temperatures someone typed for them |
| `src/system/`, `android/` | What differs between computers, iPhones and Android |
| `tools/` | Building the apps, icons and test photos |

[How it works](docs/how-it-works.md) explains where the temperatures come from. If
you change that, add a test whose true temperatures are known.
`tools/make_assets.py` draws such photos, and `tools/make_saved_photos.py` makes those
in `tests/saved`. Keep real photos out of the repository:
`samples/` is ignored for that.

## Build the apps

    tools/package.sh mac              # dist/Thermal Picker.app
    tools/package.sh windows          # dist/Thermal Picker.exe
    tools/package.sh ios-simulator    # dist/ios-simulator/Thermal Picker.app
    tools/package.sh android          # dist/Thermal Picker.apk

Building for Windows on a Mac needs `brew install mingw-w64` and
`rustup target add x86_64-pc-windows-gnu`. Building for iPhone needs Xcode and
`rustup target add aarch64-apple-ios-sim`.

Building for Android needs Java 17 or newer, `rustup target add aarch64-linux-android`,
and from Android's SDK the packages `platforms;android-36`, `build-tools;36.1.0` and an
`ndk`. Set `ANDROID_HOME` to the folder they are in. The app is signed with a key made on
your computer, which is fine for trying it out: `adb install "dist/Thermal Picker.apk"`.

## Make a release

1. Set the version in `Cargo.toml`, run `cargo check`, and describe it in
   `CHANGELOG.md` under a title with that number. In `README.md`, take out the notes
   about what the last version could not do.
2. Once that is on `main`, tag it, for example `git tag v0.5.0`, and push the tag.
   GitHub runs the checks, builds the apps and puts them in a draft release.
3. Sign the Mac app with `tools/notarize.sh`. Without this, macOS warns about the
   app and people have to allow it in System Settings.
4. Sign the Android app with `tools/sign_android.sh`. It needs the project's own key:
   phones refuse an update that is signed with another one.
5. Try the downloads, then publish the draft.

To only build the apps, run **Release** by hand on the **Actions** tab.
