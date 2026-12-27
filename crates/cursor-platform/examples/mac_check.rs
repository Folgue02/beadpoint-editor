//! Tells whether this version of macOS still lets the app work. Changes nothing visible.
//! Run with `cargo run -p cursor-platform --example mac_check`.

fn main() {
    #[cfg(target_os = "macos")]
    match cursor_platform::macos::check() {
        Ok(report) => print!("{report}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
    #[cfg(not(target_os = "macos"))]
    println!("This is only for macOS");
}
