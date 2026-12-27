//! Each tool: its description for Claude, and what it does.

use crate::drawing::{Drawing, color};
use crate::{AnyError, Content, Server, sheet};
use cursor_core::activity::{self, Kind};
use cursor_core::recolor::{Recolor, Swap};
use cursor_core::{Cursor, Hotspot, LibraryEntry, MAX_STYLES, Package, Role, Variant};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub fn list() -> Vec<Value> {
    let states: Vec<&str> = Role::ALL.iter().map(|r| r.key()).collect();
    let state = json!({ "type": "string", "enum": states });
    let text = |about: &str| json!({ "type": "string", "description": about });
    let package = text("Its id or name, from list_packages");
    let variant = text("Which variant, by name. The first one if left out");
    let note = text("What you are doing, in a few words. The user sees it live");
    let percent = json!({ "type": "number", "minimum": -100, "maximum": 100 });
    let pixels = json!({
        "type": "array", "items": { "type": "string" },
        "description": "Pixel art: one string for each row, as many characters as rows. '.' is see-through",
    });
    let tool = |name: &str, about: &str, reads: bool, required: &[&str], properties: Value| {
        json!({
            "name": name,
            "description": about,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            },
            "annotations": {
                "readOnlyHint": reads, "destructiveHint": false, "openWorldHint": false,
            },
        })
    };
    vec![
        tool(
            "drawing_guide",
            "How to draw good cursors: canvas, hotspots, style advice and a way of working. \
             Read it before drawing for the first time in a conversation.",
            true,
            &[],
            json!({}),
        ),
        tool(
            "list_packages",
            "The cursor packages in the user's library, with their variants and states. Marks the \
             one the user opened last in the app.",
            true,
            &[],
            json!({}),
        ),
        tool(
            "create_package",
            "Add a new, empty package to the library. Draw into it with draw_cursors.",
            false,
            &["name"],
            json!({
                "name": text("What to call it"),
                "author": text("Who made it, if the user said"),
            }),
        ),
        tool(
            "draw_cursors",
            "Draw or replace cursors in a package. States you don't name stay as they are.",
            false,
            &["package", "cursors", "note"],
            json!({
                "package": package, "variant": variant, "note": note,
                "defs": text("Contents of a <defs> that every svg can use: gradients, clip paths, and shapes to <use>. Never drawn by themselves"),
                "canvas": { "type": "number", "description": "Width and height of the svg drawings. 32 if left out" },
                "palette": {
                    "type": "object", "additionalProperties": { "type": "string" },
                    "description": "For pixels: a colour like #ff8800 for each character",
                },
                "cursors": {
                    "type": "array", "minItems": 1,
                    "items": {
                        "type": "object",
                        "required": ["state", "hotspot"],
                        "additionalProperties": false,
                        "properties": {
                            "state": state,
                            "hotspot": {
                                "type": "array", "items": { "type": "number" },
                                "minItems": 2, "maxItems": 2,
                                "description": "The point that clicks, [x, y] in drawing units",
                            },
                            "svg": text("Shapes, without the <svg> tag"),
                            "pixels": pixels,
                            "frames": {
                                "type": "array",
                                "description": "For animation, instead of svg or pixels",
                                "items": {
                                    "type": "object", "additionalProperties": false,
                                    "properties": {
                                        "svg": { "type": "string" },
                                        "pixels": pixels,
                                        "ms": { "type": "integer", "minimum": 10, "description": "How long it shows. 100 if left out" },
                                    },
                                },
                            },
                        },
                    },
                },
            }),
        ),
        tool(
            "get_drawing",
            "The SVG or pixels you drew a cursor from, to change and draw again. Has nothing \
             for cursors that were made or changed by hand.",
            true,
            &["package", "state"],
            json!({ "package": package, "variant": variant, "state": state }),
        ),
        tool(
            "view_package",
            "See the cursors as a picture: enlarged with a pink cross at the hotspot, and at \
             normal size on white and black. Naming one animated state shows its frames.",
            true,
            &["package"],
            json!({
                "package": package, "variant": variant,
                "states": { "type": "array", "items": state, "description": "All if left out" },
                "iteration": { "type": "integer", "description": "An earlier iteration, to compare" },
            }),
        ),
        tool(
            "edit_package",
            "Rename a package or its variants, set the author, move hotspots, change animation \
             speed, or remove states or variants.",
            false,
            &["package", "note"],
            json!({
                "package": package, "note": note,
                "variant": text("The variant that hotspots, frame_ms, remove_states and rename_variant are about"),
                "name": { "type": "string" },
                "author": { "type": "string" },
                "rename_variant": text("New name for the variant"),
                "hotspots": {
                    "type": "object",
                    "description": "New hotspots by state, [x, y] on a 32 wide canvas",
                    "additionalProperties": { "type": "array", "items": { "type": "number" } },
                },
                "frame_ms": {
                    "type": "object",
                    "description": "Milliseconds for every frame, by state",
                    "additionalProperties": { "type": "integer" },
                },
                "remove_states": { "type": "array", "items": state },
                "remove_variant": text("A variant to remove, by name"),
            }),
        ),
        tool(
            "recolor",
            "Change colours across a whole variant, keeping soft edges clean. Without any \
             changes it only tells you the main colours, which are the ones that can be \
             swapped. For big changes such as light to dark, drawing again gives cleaner results.",
            false,
            &["package"],
            json!({
                "package": package, "variant": variant, "note": note,
                "swaps": {
                    "type": "object", "additionalProperties": { "type": "string" },
                    "description": "Main colours and what they become: {\"#ffffff\": \"#ffe0b0\"}",
                },
                "hue": { "type": "number", "description": "Degrees to turn all other colours" },
                "saturation": percent, "brightness": percent,
                "as_new_variant": text("Leave this variant alone and add the result under this name"),
            }),
        ),
        tool(
            "add_variant",
            "Add a variant that starts as a copy of another, such as for a dark edition or to \
             give the user a choice.",
            false,
            &["package", "name"],
            json!({
                "package": package,
                "name": text("What to call the new variant"),
                "from": text("The variant to copy. The first one if left out"),
            }),
        ),
        tool(
            "copy_package",
            "Copy a package to a new one, to take it in another direction.",
            false,
            &["package", "name"],
            json!({
                "package": package,
                "name": text("What to call the copy"),
                "iteration": { "type": "integer", "description": "Copy an earlier iteration" },
            }),
        ),
        tool(
            "finish_iteration",
            "Say that an iteration is ready for the user to judge. Call it once the cursors \
             look right to you, not after every step, and then wait for what the user says. \
             It is kept for them to compare with the others.",
            false,
            &["package", "summary"],
            json!({
                "package": package,
                "summary": text("What is new in this iteration, in one short sentence for the user"),
            }),
        ),
        tool(
            "list_iterations",
            "Every iteration of a package so far, with who made it and what was new.",
            true,
            &["package"],
            json!({ "package": package }),
        ),
        tool(
            "go_back_to_iteration",
            "Make an earlier iteration the current one, to go on from there. None are lost.",
            false,
            &["package", "iteration"],
            json!({ "package": package, "iteration": { "type": "integer" } }),
        ),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    name: String,
    #[serde(default)]
    author: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draw {
    package: String,
    variant: Option<String>,
    note: String,
    defs: Option<String>,
    canvas: Option<f32>,
    #[serde(default)]
    palette: BTreeMap<char, String>,
    cursors: Vec<Drawing>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct One {
    package: String,
    variant: Option<String>,
    state: Role,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct View {
    package: String,
    variant: Option<String>,
    #[serde(default)]
    states: Vec<Role>,
    iteration: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    package: String,
    variant: Option<String>,
    note: String,
    name: Option<String>,
    author: Option<String>,
    rename_variant: Option<String>,
    #[serde(default)]
    hotspots: BTreeMap<Role, [f32; 2]>,
    #[serde(default)]
    frame_ms: BTreeMap<Role, u32>,
    #[serde(default)]
    remove_states: Vec<Role>,
    remove_variant: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    package: String,
    variant: Option<String>,
    #[serde(default)]
    note: String,
    #[serde(default)]
    swaps: BTreeMap<String, String>,
    #[serde(default)]
    hue: f32,
    #[serde(default)]
    saturation: f32,
    #[serde(default)]
    brightness: f32,
    as_new_variant: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Copy {
    package: String,
    name: String,
    /// For copying a variant.
    from: Option<String>,
    /// For copying a package.
    iteration: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AtIteration {
    package: String,
    iteration: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Finish {
    package: String,
    summary: String,
}

type Answer = Result<Vec<Content>, AnyError>;

fn say(text: impl Into<String>) -> Answer {
    Ok(vec![Content::Text(text.into())])
}

fn read<T: DeserializeOwned>(arguments: Value) -> Result<T, AnyError> {
    Ok(serde_json::from_value(arguments)?)
}

fn named(text: &str) -> Result<String, AnyError> {
    match text.trim() {
        "" => Err("the name can't be empty".into()),
        name if name.chars().count() > 100 => Err("that name is too long".into()),
        name => Ok(name.into()),
    }
}

/// A variant's number from its name.
fn style_of(package: &Package, name: Option<&str>) -> Result<usize, AnyError> {
    let Some(name) = name else { return Ok(0) };
    let mut all = 0..package.style_count();
    all.find(|s| package.style_label(*s).eq_ignore_ascii_case(name.trim()))
        .ok_or_else(|| {
            let all: Vec<_> = (0..package.style_count())
                .map(|s| package.style_label(s))
                .collect();
            format!(
                "There is no variant \"{name}\". There is: {}",
                all.join(", ")
            )
            .into()
        })
}

fn keys<'a>(roles: impl Iterator<Item = &'a Role>) -> String {
    let all: Vec<_> = roles.map(|r| r.key()).collect();
    if all.is_empty() {
        "none".into()
    } else {
        all.join(", ")
    }
}

/// The names the app shows for states.
fn labels<'a>(roles: impl Iterator<Item = &'a Role>) -> String {
    let all: Vec<_> = roles.map(|r| r.label()).collect();
    all.join(", ")
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// A note of the user's length: one line, not too long.
fn short(text: &str) -> String {
    let line: Vec<_> = text.split_whitespace().collect();
    line.join(" ").chars().take(200).collect()
}

impl Server {
    pub(crate) fn call(&self, name: &str, a: Value) -> Answer {
        match name {
            "drawing_guide" => {
                self.log(Kind::Looked, "", "Read how to draw cursors");
                say(include_str!("guide.md"))
            }
            "list_packages" => self.list_packages(),
            "create_package" => self.create(read(a)?),
            "draw_cursors" => self.draw(read(a)?),
            "get_drawing" => self.get_drawing(read(a)?),
            "view_package" => self.view(read(a)?),
            "edit_package" => self.edit(read(a)?),
            "recolor" => self.recolor(read(a)?),
            "add_variant" => self.add_variant(read(a)?),
            "copy_package" => self.copy(read(a)?),
            "finish_iteration" => self.finish(read(a)?),
            "list_iterations" => self.list_iterations(read(a)?),
            "go_back_to_iteration" => self.go_back(read(a)?),
            _ => Err(format!("There is no tool \"{name}\"").into()),
        }
    }

    /// Find a package by id or name. Only ever one that is in the library.
    fn find(&self, asked: &str) -> Result<LibraryEntry, AnyError> {
        let (all, _) = self.library.load()?;
        let asked = asked.trim();
        let is_id = |e: &LibraryEntry| id(e) == asked;
        if let Some(i) = all.iter().position(is_id) {
            return Ok(all.into_iter().nth(i).expect("just found"));
        }
        let matches = |e: &LibraryEntry| e.package.name.to_lowercase() == asked.to_lowercase();
        let mut found: Vec<_> = all.into_iter().filter(matches).collect();
        match found.len() {
            1 => Ok(found.remove(0)),
            0 => Err(format!("There is no package \"{asked}\". See list_packages").into()),
            _ => {
                let ids: Vec<_> = found.iter().map(id).collect();
                Err(format!(
                    "Several are called \"{asked}\". Use an id: {}",
                    ids.join(", ")
                )
                .into())
            }
        }
    }

    /// Tell the app what is going on.
    fn log(&self, kind: Kind, package: &str, text: &str) {
        // Only the live view misses out if this fails.
        let _ = activity::add(&self.data_dir, kind, package, &short(text));
    }

    /// Save a step of the work, and tell the app about it.
    fn save(&self, e: &LibraryEntry, note: &str) -> Result<String, AnyError> {
        self.library.work(&e.package, &e.path)?;
        self.log(Kind::Changed, &id(e), note);
        let name = &e.package.name;
        Ok(format!(
            "Saved \"{name}\". Call finish_iteration once it is ready for the user."
        ))
    }

    fn list_packages(&self) -> Answer {
        let (all, _) = self.library.load()?;
        if all.is_empty() {
            return say("The library is empty.");
        }
        let open = activity::last_open(&self.data_dir);
        let mut out = String::new();
        for e in &all {
            let p = &e.package;
            out += &format!("- {} (id: {}", p.name, id(e));
            if !p.author.is_empty() {
                out += &format!(", by {}", p.author);
            }
            out += ")";
            if open.as_ref() == Some(&id(e)) {
                out += " <- the user opened this one last in the app";
            }
            out += "\n";
            for s in 0..p.style_count() {
                let set = p.style(s);
                let count = set.len();
                out += &format!("  - variant \"{}\": ", p.style_label(s));
                if count == Role::ALL.len() {
                    out += "all 17 states\n";
                } else {
                    out += &format!("{count} of 17 states: {}\n", keys(set.keys()));
                }
            }
        }
        say(out)
    }

    fn create(&self, a: Create) -> Answer {
        let mut package = Package::named(named(&a.name)?);
        package.author = a.author.trim().into();
        let path = self.library.add_working(&package)?;
        let entry = LibraryEntry { path, package };
        let started = format!("Started \"{}\"", entry.package.name);
        self.log(Kind::Changed, &id(&entry), &started);
        say(format!(
            "Created \"{}\", id: {}",
            entry.package.name,
            id(&entry)
        ))
    }

    fn draw(&self, a: Draw) -> Answer {
        let mut e = self.find(&a.package)?;
        let style = style_of(&e.package, a.variant.as_deref())?;
        let mut drawn = Vec::new();
        for mut d in a.cursors {
            // Keep each drawing complete, to stand on its own later.
            let typed = d.pixels.is_some() || d.frames.iter().any(|f| f.pixels.is_some());
            if typed && d.palette.is_empty() {
                d.palette = a.palette.clone();
            } else if !typed {
                d.defs = d.defs.or_else(|| a.defs.clone());
                d.canvas = d.canvas.or(a.canvas);
            }
            drawn.push((d.cursor()?, d));
        }
        let states = keys(drawn.iter().map(|(_, d)| &d.state));
        for (cursor, d) in drawn {
            self.remember(&cursor, &d)?;
            e.package.style_mut(style).insert(d.state, cursor);
        }
        let saved = self.save(&e, &a.note)?;
        let set = e.package.style(style);
        let missing = keys(Role::BY_USE.iter().filter(|r| !set.contains_key(r)));
        say(format!(
            "{saved} Drew {states}. Still missing: {missing}. Look at it with view_package."
        ))
    }

    fn get_drawing(&self, a: One) -> Answer {
        let e = self.find(&a.package)?;
        let style = style_of(&e.package, a.variant.as_deref())?;
        let key = a.state.key();
        let cursor = e.package.style(style).get(&a.state);
        let cursor = cursor.ok_or_else(|| format!("{key} isn't drawn yet"))?;
        match self.drawing_of(cursor) {
            Some(d) => {
                // The hotspot may have been moved since.
                let size = cursor.best_size(32);
                let spot = cursor.variants()[&size].hotspot;
                let text = serde_json::to_string_pretty(&d)?;
                say(format!(
                    "Its hotspot is now {},{} at {size} px.\n{text}",
                    spot.x, spot.y
                ))
            }
            None => say(format!(
                "There is no drawing for this {key}: it was made, recoloured or changed another \
                 way. Look at it with view_package, and ask the user before redrawing it."
            )),
        }
    }

    fn view(&self, a: View) -> Answer {
        let e = self.find(&a.package)?;
        let package = match a.iteration {
            Some(n) => self.library.iteration(&e.path, n)?,
            None => e.package.clone(),
        };
        let style = style_of(&package, a.variant.as_deref())?;
        let set = package.style(style);
        let wanted = |r: &Role| a.states.is_empty() || a.states.contains(r);
        let shown: Vec<(Role, &Cursor)> = Role::BY_USE
            .into_iter()
            .filter(wanted)
            .filter_map(|r| Some((r, set.get(&r)?)))
            .collect();
        if shown.is_empty() {
            return say("There is nothing drawn to see yet.");
        }
        let looked = match (a.iteration, &a.states[..]) {
            (Some(n), _) => format!("Looked at iteration {n}"),
            (None, []) => "Looked at the result".into(),
            (None, some) => format!("Looked closely at {}", labels(some.iter())),
        };
        self.log(Kind::Looked, &id(&e), &looked);
        if let ([(role, cursor)], 1) = (&shown[..], a.states.len())
            && cursor.is_animated()
        {
            let (png, picked) = sheet::frames(cursor)?;
            let total: u32 = cursor.durations_ms().iter().sum();
            let text = format!(
                "{}: {} frames lasting {total} ms. Shown, 4 in a row: {picked:?}",
                role.key(),
                cursor.frame_count()
            );
            return Ok(vec![Content::Text(text), Content::Png(png)]);
        }
        let mut text = format!(
            "\"{}\", variant \"{}\". In rows of 4:\n",
            package.name,
            package.style_label(style)
        );
        for (i, (role, cursor)) in shown.iter().enumerate() {
            text += &format!("{}. {}", i + 1, role.key());
            if cursor.is_animated() {
                text += &format!(" ({} frames)", cursor.frame_count());
            }
            text += "\n";
        }
        Ok(vec![
            Content::Text(text),
            Content::Png(sheet::overview(&shown)?),
        ])
    }

    fn edit(&self, a: Edit) -> Answer {
        let mut e = self.find(&a.package)?;
        let style = style_of(&e.package, a.variant.as_deref())?;
        let gone = match &a.remove_variant {
            Some(name) if e.package.style_count() > 1 => Some(style_of(&e.package, Some(name))?),
            Some(_) => return Err("the last variant can't be removed".into()),
            None => None,
        };
        if let Some(name) = &a.name {
            e.package.name = named(name)?;
        }
        if let Some(author) = &a.author {
            e.package.author = author.trim().into();
        }
        if let Some(name) = &a.rename_variant {
            e.package.rename_style(style, named(name)?);
        }
        let set = e.package.style_mut(style);
        let missing = |r: &Role| format!("{} isn't drawn yet", r.key());
        for (role, [x, y]) in &a.hotspots {
            if !(0.0..=32.0).contains(x) || !(0.0..=32.0).contains(y) {
                return Err(format!("the hotspot of {} must be from 0 to 32", role.key()).into());
            }
            let cursor = set.get_mut(role).ok_or_else(|| missing(role))?;
            let moved = cursor.variants().iter().map(|(size, v)| {
                let at = |v: f32| (v * *size as f32 / 32.0) as u32;
                let hotspot = Hotspot {
                    x: at(*x),
                    y: at(*y),
                };
                let frames = v.frames.clone();
                (*size, Variant { hotspot, frames })
            });
            let new = Cursor::new(cursor.durations_ms().to_vec(), moved.collect())?;
            *cursor = new;
        }
        for (role, ms) in &a.frame_ms {
            let cursor = set.get_mut(role).ok_or_else(|| missing(role))?;
            (0..cursor.frame_count()).for_each(|i| cursor.set_duration(i, *ms));
        }
        for role in &a.remove_states {
            set.remove(role).ok_or_else(|| missing(role))?;
        }
        if let Some(gone) = gone {
            e.package.remove_style(gone);
        }
        say(self.save(&e, &a.note)?)
    }

    fn recolor(&self, a: Colors) -> Answer {
        let mut e = self.find(&a.package)?;
        let style = style_of(&e.package, a.variant.as_deref())?;
        let set = e.package.style(style);
        let mut recolor = Recolor::of(set);
        let main: Vec<_> = recolor.swaps.iter().map(|s| hex(s.from)).collect();
        let main = format!("Main colours: {}.", main.join(", "));
        let limit = |v: f32, max: f32| {
            if v.is_finite() {
                v.clamp(-max, max)
            } else {
                0.0
            }
        };
        recolor.hue = limit(a.hue, 360.0);
        recolor.saturation = limit(a.saturation, 100.0);
        recolor.brightness = limit(a.brightness, 100.0);
        for (from, to) in &a.swaps {
            let ([r, g, b, _], [r2, g2, b2, _]) = (color(from)?, color(to)?);
            // Only main colours: ones in between would fight over the shades around them.
            let away = |s: &&mut Swap| {
                let pairs = s.from.into_iter().zip([r, g, b]);
                pairs
                    .map(|(a, b)| u32::from(a.abs_diff(b)).pow(2))
                    .sum::<u32>()
            };
            let nearest = recolor.swaps.iter_mut().min_by_key(away);
            let nearest = nearest.filter(|s| away(s) < 48 * 48);
            let swap = nearest.ok_or_else(|| format!("{from} isn't a main colour. {main}"))?;
            if swap.to.replace([r2, g2, b2]).is_some() {
                let which = hex(swap.from);
                return Err(format!("two of those are nearest to {which}. {main}").into());
            }
        }
        if recolor.changes_nothing() {
            return say(main);
        }
        let new = recolor.apply(set);
        match &a.as_new_variant {
            Some(name) => {
                self.room(&e.package, name)?;
                e.package.add_style(named(name)?, new);
            }
            None => *e.package.style_mut(style) = new,
        }
        let note = if a.note.trim().is_empty() {
            "Recoloured"
        } else {
            &a.note
        };
        say(format!("{} It had these. {main}", self.save(&e, note)?))
    }

    /// Whether a variant with this name can be added.
    fn room(&self, package: &Package, name: &str) -> Result<(), AnyError> {
        if package.style_count() >= MAX_STYLES {
            return Err(format!("a package can't have more than {MAX_STYLES} variants").into());
        }
        // Variants are found by name here.
        if style_of(package, Some(name)).is_ok() {
            return Err(format!("there already is a variant \"{name}\"").into());
        }
        Ok(())
    }

    fn add_variant(&self, a: Copy) -> Answer {
        let mut e = self.find(&a.package)?;
        let name = named(&a.name)?;
        self.room(&e.package, &name)?;
        let from = style_of(&e.package, a.from.as_deref())?;
        let cursors = e.package.style(from).clone();
        e.package.add_style(name.clone(), cursors);
        say(self.save(&e, &format!("Added the variant \"{name}\""))?)
    }

    fn copy(&self, a: Copy) -> Answer {
        let e = self.find(&a.package)?;
        let mut package = match a.iteration {
            Some(n) => self.library.iteration(&e.path, n)?,
            None => e.package.clone(),
        };
        package.name = named(&a.name)?;
        // Not as Claude's own work, so that where it started is kept as iteration 0.
        let path = self.library.add(&package)?;
        let entry = LibraryEntry { path, package };
        let copied = format!("Copied \"{}\"", e.package.name);
        self.log(Kind::Changed, &id(&entry), &copied);
        say(format!(
            "Created \"{}\", id: {}",
            entry.package.name,
            id(&entry)
        ))
    }

    fn finish(&self, a: Finish) -> Answer {
        let e = self.find(&a.package)?;
        if (0..e.package.style_count()).all(|s| e.package.style(s).is_empty()) {
            return Err("Nothing is drawn yet".into());
        }
        let summary = short(&a.summary);
        let number = self.library.finish(&e.path, &summary)?;
        let text = format!("Iteration {number} is ready: {summary}");
        self.log(Kind::Finished, &id(&e), &text);
        say(format!(
            "Iteration {number} of \"{}\" is in the app for the user to compare. Tell them what \
             is new, ask what to change, and wait for their answer.",
            e.package.name
        ))
    }

    fn list_iterations(&self, a: AtIteration) -> Answer {
        let e = self.find(&a.package)?;
        let all = self.library.iterations(&e.path);
        if all.is_empty() {
            return say("There are none yet. Make one with finish_iteration.");
        }
        let current = self.library.current(&e.path);
        let lines = all.iter().map(|v| {
            let now = if Some(v.number) == current {
                " <- the package is this one now"
            } else {
                ""
            };
            format!("{}. {} ({}){now}\n", v.number, v.note.text, v.note.by)
        });
        let mut out: String = lines.collect();
        if current.is_none() {
            out += "The package has changes since that aren't in an iteration yet.";
        }
        say(out)
    }

    fn go_back(&self, a: AtIteration) -> Answer {
        let e = self.find(&a.package)?;
        let number = a.iteration.ok_or("which iteration?")?;
        self.library.go_back(&e.path, number)?;
        let text = format!("Went back to iteration {number}");
        self.log(Kind::Changed, &id(&e), &text);
        say(format!(
            "\"{}\" is iteration {number} again.",
            e.package.name
        ))
    }
}

fn id(e: &LibraryEntry) -> String {
    let stem = e.path.file_stem().unwrap_or_default();
    stem.to_string_lossy().into_owned()
}
