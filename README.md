# Metal Git

## What's this?

Metal Git is a GUI Git frontend written in Rust with `gtk4-rs` and `git2-rs`.

The application opens the Git repository in the current working directory.

## Caution

This program is now in experimental stage. It may destroy your files or repositories, so use carefully.

## Build and run

Install build dependencies first. This project requires GTK 4.14 or later, libgit2, CMake, and `glib-compile-resources`.

Use a recent Rust toolchain, then run:

```bash
$ cargo run
```

To build a release binary:

```bash
$ cargo build --release
$ sudo cp target/release/metal-git /usr/local/bin
```

If `glib-compile-resources` is missing, install the GLib development tools package provided by your distribution.

## Ubuntu packages

On Ubuntu 24.04 or later:

```bash
$ sudo apt install libgtk-4-dev libgit2-dev libglib2.0-dev-bin cmake
```

## End-to-end test dependencies

The end-to-end tests run Metal Git as a separate process and drive it from outside through AT-SPI with [waydriver](https://docs.rs/crate/waydriver), which starts a headless Mutter session for each test. They run on Linux only, and need more packages than the build does. Metal Git itself does not need them to build or run.

On Ubuntu 24.04 or later, install what waydriver needs, as listed in its [Getting Started](https://waydriver.io/getting-started.html), and the two packages Metal Git's tests add:

```bash
# waydriver
$ sudo apt install pkg-config libglib2.0-dev libgstreamer1.0-dev \
    libgstreamer-plugins-base1.0-dev mutter pipewire wireplumber \
    gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
    gstreamer1.0-pipewire at-spi2-core dbus
# Metal Git's tests
$ sudo apt install git librsvg2-common
```

The tests check the repository with `git`. `librsvg2-common` draws the app's icons, so that the screenshot of a failed test is readable; a desktop usually has it already.

Build Metal Git, then run the tests in `e2e/`:

```bash
$ cargo build
$ cd e2e && cargo test
```

They use your session bus for AT-SPI. Where there is none, run them under `dbus-run-session -- cargo test`. In the Workshop, `workshop run dev -- e2e-tests` builds Metal Git and runs them that way, as CI does. They run the binary at `target/debug/metal-git`; set `METAL_GIT_BIN` to run another. When a test fails, its AT-SPI tree, a screenshot and the app's output are written to `target/e2e-report/<test name>/`.

## Debian package

Build a `.deb` package with [cargo-deb](https://github.com/kornelski/cargo-deb) and install it:

```bash
$ cargo install cargo-deb
$ cargo deb
$ sudo apt install ./target/debian/metal-git_*.deb
```

The package depends on the libraries of the Ubuntu release it is built on, so build it on the oldest release you want to install it on.

## Author

Yoichi Imai <sunnyone41@gmail.com>
