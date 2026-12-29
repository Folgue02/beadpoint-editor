//! Talks to the server as Claude would.

use cursor_core::{Library, Package, Role};
use cursor_mcp::Server;
use serde_json::{Value, json};
use tempfile::TempDir;

struct Chat {
    server: Server,
    tmp: TempDir,
}

fn chat() -> Chat {
    let tmp = tempfile::tempdir().unwrap();
    let server = Server::new(tmp.path()).unwrap();
    Chat { server, tmp }
}

impl Chat {
    fn ask(&self, method: &str, params: Value) -> Value {
        let line = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
        let answer = self.server.handle(&line.to_string()).unwrap();
        assert!(!answer.contains('\n'));
        let answer: Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["id"], 7);
        answer
    }
    fn call(&self, tool: &str, arguments: Value) -> (bool, Vec<Value>) {
        let r = self.ask(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        );
        let r = &r["result"];
        let content = r["content"].as_array().unwrap().clone();
        (r["isError"] == false, content)
    }
    fn ok(&self, tool: &str, arguments: Value) -> String {
        let (ok, content) = self.call(tool, arguments);
        let text = content[0]["text"].as_str().unwrap().to_owned();
        assert!(ok, "{tool}: {text}");
        text
    }
    fn fails(&self, tool: &str, arguments: Value) -> String {
        let (ok, content) = self.call(tool, arguments);
        let text = content[0]["text"].as_str().unwrap().to_owned();
        assert!(!ok, "{tool} should have failed: {text}");
        text
    }
    fn library(&self) -> Library {
        Library::open(self.tmp.path().join("library")).unwrap()
    }
    fn package(&self) -> Package {
        self.library().load().unwrap().0.remove(0).package
    }
}

const RED_BOX: &str = "<rect width='16' height='16' fill='#ff0000'/>";

fn draw(svg: &str, note: &str) -> Value {
    json!({
        "package": "frost", "note": note,
        "cursors": [{ "state": "arrow", "hotspot": [8, 4], "svg": svg }],
    })
}

#[test]
fn introduces_itself() {
    let c = chat();
    let asked = json!({ "protocolVersion": "2025-06-18", "capabilities": {} });
    let r = c.ask("initialize", asked);
    assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
    let r = c.ask("initialize", json!({ "protocolVersion": "1999-01-01" }));
    assert_eq!(r["result"]["protocolVersion"], "2025-11-25");
    let note = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    assert_eq!(c.server.handle(note), None);
    assert_eq!(c.ask("nonsense", json!({}))["error"]["code"], -32601);
    assert!(c.server.handle("{oops").unwrap().contains("-32700"));

    // Every tool listed exists, and explains itself.
    for tool in c.ask("tools/list", json!({}))["result"]["tools"]
        .as_array()
        .unwrap()
    {
        let name = tool["name"].as_str().unwrap();
        assert!(tool["description"].as_str().unwrap().len() > 20);
        let (_, content) = c.call(name, json!({}));
        let text = content[0]["text"].as_str().unwrap();
        assert!(!text.contains("There is no tool"), "{name}");
    }
    assert!(c.ok("drawing_guide", json!({})).contains("hotspot"));
}

#[test]
fn draws_edits_and_goes_back() {
    let c = chat();
    assert!(
        c.ok("create_package", json!({ "name": "Frost" }))
            .contains("id: frost")
    );
    assert!(!c.ok("list_packages", json!({})).contains("opened"));
    cursor_core::activity::note_open(c.tmp.path(), "frost").unwrap();
    let all = c.ok("list_packages", json!({}));
    assert!(
        all.contains("(id: frost) <- the user opened this one"),
        "{all}"
    );
    c.ok("draw_cursors", draw(RED_BOX, "A red box"));
    let p = c.package();
    let arrow = &p.cursors[&Role::Arrow];
    assert_eq!(arrow.sizes().collect::<Vec<_>>(), [32, 48, 64, 96, 128]);
    let at = |size: u32, x, y| arrow.frame(size, 0).unwrap().get(x, y).unwrap();
    assert_eq!(at(128, 63, 63), [255, 0, 0, 255]);
    assert_eq!(at(128, 64, 63), [0; 4]);
    let spot = arrow.variant(64).unwrap().hotspot;
    assert_eq!((spot.x, spot.y), (16, 8));

    c.ok(
        "finish_iteration",
        json!({ "package": "frost", "summary": "Red" }),
    );

    // What it was drawn from comes back, whichever iteration is current.
    let blue = RED_BOX.replace("ff0000", "0000ff");
    c.ok("draw_cursors", draw(&blue, "Blue instead"));
    let state = json!({ "package": "Frost", "state": "arrow" });
    assert!(c.ok("get_drawing", state.clone()).contains("#0000ff"));
    let finish = |summary: &str| json!({ "package": "frost", "summary": summary });
    c.ok("finish_iteration", finish("Blue"));
    let all = c.ok("list_iterations", json!({ "package": "frost" }));
    assert!(
        all.contains("1. Red (Claude)\n2. Blue (Claude) <-"),
        "{all}"
    );
    c.fails("finish_iteration", finish("Nothing new"));
    let back = json!({ "package": "frost", "iteration": 1 });
    c.ok("view_package", back.clone());
    c.ok("go_back_to_iteration", back);
    assert_eq!(c.package(), p);
    assert!(c.ok("get_drawing", state.clone()).contains("#ff0000"));

    // But not once it was changed by hand.
    let mut edited = p.clone();
    let arrow = edited.cursors.get_mut(&Role::Arrow).unwrap();
    arrow.frame_mut(32, 0).unwrap().set(0, 0, [1; 4]);
    let l = c.library();
    l.save(&edited, &l.path_of("frost")).unwrap();
    assert!(c.ok("get_drawing", state).contains("no drawing"));

    // The app can follow all of it.
    let steps = cursor_core::activity::read(c.tmp.path());
    let steps: Vec<_> = steps.iter().map(|s| s.text.as_str()).collect();
    assert_eq!(
        steps,
        [
            "Started \"Frost\"",
            "A red box",
            "Iteration 1 is ready: Red",
            "Blue instead",
            "Iteration 2 is ready: Blue",
            "Looked at iteration 1",
            "Went back to iteration 1",
        ]
    );
}

#[test]
fn animates_and_draws_pixel_art() {
    let c = chat();
    c.ok("create_package", json!({ "name": "Frost" }));
    let mut rows = vec!["........".to_owned(); 8];
    rows[2] = "..##....".into();
    let turn = |a: u32| {
        let svg = format!("<use href='#s' transform='rotate({a} 16 16)'/>");
        json!({ "svg": svg, "ms": 50 })
    };
    c.ok(
        "draw_cursors",
        json!({
            "package": "frost", "note": "Two at once",
            "defs": "<defs><path id='s' d='M16 0H32V16H16Z'/></defs>",
            "palette": { "#": "#00ff0080" },
            "cursors": [
                { "state": "wait", "hotspot": [16, 16], "frames": [turn(0), turn(90)] },
                { "state": "text", "hotspot": [2, 2], "pixels": rows },
            ],
        }),
    );
    let set = c.package().cursors;
    let wait = &set[&Role::Wait];
    assert_eq!(wait.durations_ms(), [50, 50]);
    let black = Some([0, 0, 0, 255]);
    assert_eq!(wait.frame(32, 0).unwrap().get(20, 4), black);
    assert_eq!(wait.frame(32, 1).unwrap().get(20, 20), black);
    let text = &set[&Role::Text];
    assert_eq!(text.frame(8, 0).unwrap().get(2, 2), Some([0, 255, 0, 128]));
    assert_eq!(
        text.frame(64, 0).unwrap().get(31, 23),
        Some([0, 255, 0, 128])
    );

    let (ok, content) = c.call("view_package", json!({ "package": "frost" }));
    assert!(ok && content[1]["type"] == "image" && content[1]["mimeType"] == "image/png");
    let one = json!({ "package": "frost", "states": ["wait"] });
    assert!(
        c.ok("view_package", one)
            .contains("2 frames lasting 100 ms")
    );
    let slow = json!({
        "package": "frost", "note": "Slower",
        "frame_ms": { "wait": 80 }, "hotspots": { "wait": [4, 8] }, "remove_states": ["text"],
    });
    c.ok("edit_package", slow);
    let set = c.package().cursors;
    assert_eq!(set[&Role::Wait].durations_ms(), [80, 80]);
    let spot = set[&Role::Wait].variant(128).unwrap().hotspot;
    assert_eq!(((spot.x, spot.y), set.len()), ((16, 32), 1));
}

#[test]
fn shared_shapes_show_only_where_they_are_used() {
    let c = chat();
    c.ok("create_package", json!({ "name": "Frost" }));
    let shape = "<path id='s' d='M0 0H8V8H0Z' fill='#ff0000'/>";
    // With or without a <defs> of its own.
    for defs in [shape.to_owned(), format!("<defs>{shape}</defs>")] {
        let text =
            json!({ "state": "text", "hotspot": [1, 1], "svg": "<path d='M20 20h4v4h-4z'/>" });
        let used = "<use href='#s' x='16'/>";
        c.ok(
            "draw_cursors",
            json!({
                "package": "frost", "note": "Shared", "defs": defs,
                "cursors": [text, { "state": "arrow", "hotspot": [1, 1], "svg": used }],
            }),
        );
        let set = c.package().cursors;
        let at = |role, x| set[&role].frame(32, 0).unwrap().get(x, 4).unwrap();
        assert_eq!(at(Role::Text, 4), [0; 4]);
        assert_eq!(at(Role::Arrow, 4), [0; 4]);
        assert_eq!(at(Role::Arrow, 20), [255, 0, 0, 255]);
    }
}

#[test]
fn variants_and_colours() {
    let c = chat();
    c.ok("create_package", json!({ "name": "Frost" }));
    c.ok("draw_cursors", draw(RED_BOX, "Red"));
    let main = c.ok("recolor", json!({ "package": "frost" }));
    assert_eq!(main, "Main colours: #ff0000.");
    c.ok(
        "recolor",
        json!({ "package": "frost", "swaps": { "#ff0000": "#102030" }, "as_new_variant": "Night" }),
    );
    c.ok(
        "add_variant",
        json!({ "package": "frost", "name": "Copy", "from": "night" }),
    );
    let p = c.package();
    let corner = |s: usize| {
        p.style(s)[&Role::Arrow]
            .frame(32, 0)
            .unwrap()
            .get(1, 1)
            .unwrap()
    };
    assert_eq!(corner(0), [255, 0, 0, 255]);
    assert_eq!([corner(1), corner(2)], [[16, 32, 48, 255]; 2]);
    c.fails(
        "add_variant",
        json!({ "package": "frost", "name": "night" }),
    );
    c.ok(
        "edit_package",
        json!({ "package": "frost", "note": "-", "remove_variant": "Copy", "name": "Ice" }),
    );
    let p = c.package();
    assert_eq!((p.name.as_str(), p.style_count()), ("Ice", 2));

    c.ok("copy_package", json!({ "package": "ice", "name": "Fire" }));
    assert_eq!(c.library().load().unwrap().0.len(), 2);
}

#[test]
fn mistakes_change_nothing() {
    let c = chat();
    let secret = c.tmp.path().join("secret.svg");
    std::fs::write(&secret, "<svg xmlns='http://www.w3.org/2000/svg' width='9' height='9'><rect width='9' height='9'/></svg>").unwrap();
    c.ok("create_package", json!({ "name": "Frost" }));
    let before = c.package();
    c.fails("draw_cursors", draw("<rect", "Broken"));
    c.fails("draw_cursors", draw("<svg></svg>", "Whole file"));
    c.fails(
        "draw_cursors",
        json!({ "package": "../frost", "note": "", "cursors": [] }),
    );
    let mut outside = draw(RED_BOX, "Outside");
    outside["cursors"][0]["hotspot"] = json!([40, 1]);
    c.fails("draw_cursors", outside);
    // The second is wrong, so the first isn't kept either.
    let mut half = draw(RED_BOX, "Half");
    let bad = json!({ "state": "text", "hotspot": [1, 1], "pixels": ["##"] });
    half["cursors"].as_array_mut().unwrap().push(bad);
    c.fails("draw_cursors", half);
    let wrong = json!({ "package": "frost", "note": "", "states": 4 });
    c.fails("view_package", wrong);
    assert_eq!(c.package(), before);

    // Drawings can't read files.
    let file = format!(
        "<image href='{}' width='32' height='32'/>",
        secret.display()
    );
    c.ok("draw_cursors", draw(&file, "A file"));
    let arrow = c.package().cursors[&Role::Arrow].clone();
    assert!(arrow.frame(32, 0).unwrap().data().iter().all(|b| *b == 0));
}

#[test]
fn claude_hears_of_an_update_once() {
    let chat = chat();
    let answer = || chat.call("list_packages", json!({})).1;
    let start = || {
        let r = chat.ask("initialize", json!({}));
        r["result"]["instructions"].as_str().unwrap().to_owned()
    };
    assert_eq!(answer().len(), 1);
    let note = |version: &str| {
        std::fs::write(
            cursor_platform::versions::app_file(chat.tmp.path()),
            version,
        )
        .unwrap();
    };
    note(cursor_platform::VERSION);
    assert_eq!(answer().len(), 1);
    assert!(!start().contains("don't match"));

    note("99.0.0");
    let told = answer();
    assert!(
        told[1]["text"]
            .as_str()
            .unwrap()
            .contains("updated to version 99.0.0")
    );
    assert_eq!(answer().len(), 1);
    assert!(start().contains("99.0.0"));
    // The app is the one left behind.
    note("0.0.1");
    let told = answer();
    assert!(told[1]["text"].as_str().unwrap().contains("open it again"));
}

/// The app asks this to notice a helper that doesn't belong with it.
#[cfg(target_os = "linux")]
#[test]
fn the_program_says_its_version_and_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_beadpoint-mcp"))
        .arg(cursor_platform::ABOUT)
        .env("XDG_DATA_HOME", tmp.path())
        .output()
        .unwrap();
    let folder = tmp.path().join("Beadpoint");
    let wanted = format!("{}\n{}\n", cursor_platform::VERSION, folder.display());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), wanted);
}

/// Each way to connect leaves its own note, so the app knows which one is behind.
#[test]
fn the_program_notes_how_it_was_started() {
    use cursor_platform::versions::Via;
    use std::io::Write;
    use std::process::{Command, Stdio};
    for via in Via::ALL {
        let tmp = tempfile::tempdir().unwrap();
        let mut run = Command::new(env!("CARGO_BIN_EXE_beadpoint-mcp"))
            .args(via.option())
            .arg("--data-dir")
            .arg(tmp.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let ping = br#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        run.stdin.take().unwrap().write_all(ping).unwrap();
        assert!(run.wait().unwrap().success());
        for v in Via::ALL {
            assert_eq!(v.seen_file(tmp.path()).exists(), v == via, "{via:?} {v:?}");
        }
        let noted = std::fs::read_to_string(via.seen_file(tmp.path())).unwrap();
        assert_eq!(noted, cursor_platform::VERSION);
    }
}
