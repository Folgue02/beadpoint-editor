//! A Model Context Protocol server: lets Claude make cursor packages. It speaks JSON-RPC,
//! one message to a line, over standard input and output.

use cursor_mcp::Server;
use cursor_platform::{ABOUT, DESKTOP_SEEN, FOR_DESKTOP, VERSION};
use std::io::{BufRead, Write};

fn main() -> Result<(), cursor_mcp::AnyError> {
    let mut data_dir = cursor_platform::data_dir();
    let mut for_desktop = false;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match (arg.to_str(), args.len()) {
            (Some(FOR_DESKTOP), _) => for_desktop = true,
            (Some(ABOUT), _) => {
                println!("{}", cursor_platform::about());
                return Ok(());
            }
            (Some("--data-dir"), 1..) => data_dir = args.next().expect("counted").into(),
            _ => return Err("usage: beadpoint-mcp [--data-dir <folder>]".into()),
        }
    }
    let server = Server::new(&data_dir)?;
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        if let Some(answer) = server.handle(&line?) {
            // The first message answered means Claude is really there.
            if std::mem::take(&mut for_desktop) {
                // Without it, only the app's status is behind.
                let _ = std::fs::write(data_dir.join(DESKTOP_SEEN), VERSION);
            }
            writeln!(out, "{answer}")?;
            out.flush()?;
        }
    }
    Ok(())
}
