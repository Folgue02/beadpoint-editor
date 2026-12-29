//! A Model Context Protocol server: lets Claude make cursor packages. It speaks JSON-RPC,
//! one message to a line, over standard input and output.

use cursor_mcp::Server;
use cursor_platform::{ABOUT, VERSION, versions::Via};
use std::io::{BufRead, Write};

fn main() -> Result<(), cursor_mcp::AnyError> {
    let mut data_dir = cursor_platform::data_dir();
    let mut via = Via::Other;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        let known = Via::ALL.into_iter().find(|v| v.option() == arg.to_str());
        match (arg.to_str(), args.len()) {
            (Some(_), _) if known.is_some() => via = known.expect("just checked"),
            (Some(ABOUT), _) => {
                println!("{}", cursor_platform::about());
                return Ok(());
            }
            (Some("--data-dir"), 1..) => data_dir = args.next().expect("counted").into(),
            _ => return Err("usage: beadpoint-mcp [--data-dir <folder>]".into()),
        }
    }
    let server = Server::new(&data_dir)?.via(via);
    let mut noted = false;
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        if let Some(answer) = server.handle(&line?) {
            // The first message answered means Claude is really there.
            if !std::mem::replace(&mut noted, true) {
                // Without it, only the app's status is behind.
                let _ = std::fs::write(via.seen_file(&data_dir), VERSION);
            }
            writeln!(out, "{answer}")?;
            out.flush()?;
        }
    }
    Ok(())
}
