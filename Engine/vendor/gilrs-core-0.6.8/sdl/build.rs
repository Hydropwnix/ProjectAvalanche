//! Project Avalanche patch T31 (`Engine/vendor/PATCHES.md`): SDL 3.4.20 (`sdl3-src`, its release's source) built with
//! CMake as a static library that holds its gamepad drivers and what they need, nothing else. Needs CMake 3.16 or
//! newer and the target's C compiler: Visual Studio's C++ tools for MSVC, MinGW-w64 for `x86_64-pc-windows-gnu`.

use std::{env, path::PathBuf, process::exit};

/// SDL's CMake options (`CMakeLists.txt`, "Subsystems" and below). What is off here is not compiled.
const OPTIONS: [(&str, bool); 28] = [
    ("SDL_STATIC", true),
    ("SDL_SHARED", false),
    ("SDL_TEST_LIBRARY", false),
    ("SDL_TESTS", false),
    ("SDL_EXAMPLES", false),
    ("SDL_INSTALL", false),
    ("SDL_UNINSTALL", false),
    ("SDL_CCACHE", false),
    // The C library's own functions, which Rust's programs link anyway.
    ("SDL_LIBC", true),
    ("SDL_AUDIO", false),
    ("SDL_VIDEO", false),
    ("SDL_GPU", false),
    ("SDL_RENDER", false),
    ("SDL_CAMERA", false),
    ("SDL_HAPTIC", false),
    ("SDL_POWER", false),
    ("SDL_SENSOR", false),
    ("SDL_DIALOG", false),
    ("SDL_TRAY", false),
    // The gamepads, over SDL's own HID layer (Windows' `hid.dll`, no libusb).
    ("SDL_JOYSTICK", true),
    ("SDL_HIDAPI", true),
    ("SDL_HIDAPI_JOYSTICK", true),
    ("SDL_HIDAPI_LIBUSB", false),
    // SDL's virtual gamepads: `tests/sdl_virtual.rs` tests the backend with them.
    ("SDL_VIRTUAL_JOYSTICK", true),
    // Of SDL's other gamepad drivers on Windows, XInput has to be built (`SDL_windowsjoystick.c` asks for it or
    // DirectInput, for the Raw Input driver, which has no option): the backend switches both off when it starts SDL.
    // For the last two SDL has no option either; they are what its header checks answer, given in the checks' place.
    ("SDL_XINPUT", true),
    ("SDL_DIRECTX", false),
    ("HAVE_WINDOWS_GAMING_INPUT_H", false),
    ("HAVE_GAMEINPUT_H", false),
];

/// The system libraries SDL names for Windows (`CMakeLists.txt`, `sdl_link_dependency(base LIBS …)`).
const SYSTEM_LIBRARIES: [&str; 12] = [
    "kernel32", "user32", "gdi32", "winmm", "imm32", "ole32", "oleaut32", "version", "uuid", "advapi32", "setupapi",
    "shell32",
];

fn fail(message: &str) -> ! {
    println!("cargo::error=gilrs-core-sdl: {message}");
    exit(1)
}

fn cfg(name: &str) -> String {
    env::var(format!("CARGO_CFG_{name}")).unwrap_or_default()
}

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    if cfg("TARGET_OS") != "windows" {
        fail("SDL is built for Windows only (gilrs-core reads the other systems' pads itself)");
    }
    let Some(out) = env::var_os("OUT_DIR").map(PathBuf::from) else {
        fail("no OUT_DIR: run by cargo only");
    };
    let msvc = cfg("TARGET_ENV") == "msvc";
    let libraries = out.join("lib");

    let mut config = cmake::Config::new(sdl3_src::SOURCE_DIR);
    // Always the release build: SDL's debug assertions open a message box, and Rust links the release C runtime in
    // every profile.
    config
        .profile("Release")
        .build_target("SDL3-static")
        .define("CMAKE_ARCHIVE_OUTPUT_DIRECTORY_RELEASE", &libraries)
        .define("SDL_REVISION", sdl3_src::REVISION);
    for (option, on) in OPTIONS {
        config.define(option, if on { "ON" } else { "OFF" });
    }
    if msvc {
        // CMake adds the C runtime's switch itself (policy CMP0091), after the one the `cmake` crate passes, and by
        // default it is `/MD`: the program would need the Visual C++ runtime's DLLs although Rust links it statically.
        let runtime = if cfg("TARGET_FEATURE").split(',').any(|f| f == "crt-static") {
            "MultiThreaded"
        } else {
            "MultiThreadedDLL"
        };
        config.define("CMAKE_MSVC_RUNTIME_LIBRARY", runtime);
    }
    config.build();

    let (name, file) = if msvc { ("SDL3-static", "SDL3-static.lib") } else { ("SDL3", "libSDL3.a") };
    if !libraries.join(file).is_file() {
        fail(&format!("CMake made no {file} in {}", libraries.display()));
    }
    println!("cargo::rustc-link-search=native={}", libraries.display());
    println!("cargo::rustc-link-lib=static={name}");
    for library in SYSTEM_LIBRARIES {
        println!("cargo::rustc-link-lib={library}");
    }
}
