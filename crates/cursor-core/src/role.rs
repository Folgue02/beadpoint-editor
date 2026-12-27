use serde::{Deserialize, Serialize};

/// The 17 cursor states Windows lets you replace, in Windows' scheme order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Arrow,
    Help,
    AppStarting,
    Wait,
    Crosshair,
    Text,
    Pen,
    Unavailable,
    SizeNs,
    SizeWe,
    SizeNwse,
    SizeNesw,
    Move,
    UpArrow,
    Link,
    Pin,
    Person,
}

impl Role {
    pub const ALL: [Role; 17] = [
        Role::Arrow,
        Role::Help,
        Role::AppStarting,
        Role::Wait,
        Role::Crosshair,
        Role::Text,
        Role::Pen,
        Role::Unavailable,
        Role::SizeNs,
        Role::SizeWe,
        Role::SizeNwse,
        Role::SizeNesw,
        Role::Move,
        Role::UpArrow,
        Role::Link,
        Role::Pin,
        Role::Person,
    ];

    /// Roughly how often each is seen in everyday use, for showing to people.
    /// [`ALL`](Self::ALL) stays in the order Windows' own files need.
    pub const BY_USE: [Role; 17] = [
        Role::Arrow,
        Role::Link,
        Role::Text,
        Role::Wait,
        Role::AppStarting,
        Role::SizeWe,
        Role::SizeNs,
        Role::SizeNwse,
        Role::SizeNesw,
        Role::Move,
        Role::Unavailable,
        Role::Crosshair,
        Role::Help,
        Role::Pen,
        Role::UpArrow,
        Role::Pin,
        Role::Person,
    ];

    fn info(self) -> (&'static str, &'static str, &'static str) {
        // (file/key name, label, registry value)
        match self {
            Role::Arrow => ("arrow", "Normal", "Arrow"),
            Role::Help => ("help", "Help", "Help"),
            Role::AppStarting => ("app_starting", "Working", "AppStarting"),
            Role::Wait => ("wait", "Busy", "Wait"),
            Role::Crosshair => ("crosshair", "Precision", "Crosshair"),
            Role::Text => ("text", "Text", "IBeam"),
            Role::Pen => ("pen", "Handwriting", "NWPen"),
            Role::Unavailable => ("unavailable", "Unavailable", "No"),
            Role::SizeNs => ("size_ns", "Resize vertical", "SizeNS"),
            Role::SizeWe => ("size_we", "Resize horizontal", "SizeWE"),
            Role::SizeNwse => ("size_nwse", "Resize diagonal \\", "SizeNWSE"),
            Role::SizeNesw => ("size_nesw", "Resize diagonal /", "SizeNESW"),
            Role::Move => ("move", "Move", "SizeAll"),
            Role::UpArrow => ("up_arrow", "Alternate", "UpArrow"),
            Role::Link => ("link", "Link", "Hand"),
            Role::Pin => ("pin", "Location", "Pin"),
            Role::Person => ("person", "Person", "Person"),
        }
    }

    pub fn key(self) -> &'static str {
        self.info().0
    }
    pub fn label(self) -> &'static str {
        self.info().1
    }
    /// Value name under `HKCU\Control Panel\Cursors`.
    pub fn registry_name(self) -> &'static str {
        self.info().2
    }

    /// Guess the role from a file name such as `aero_busy.ani`.
    pub fn guess(stem: &str) -> Option<Role> {
        let lower = stem.to_lowercase();
        let tokens: Vec<&str> = lower
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        let joined = tokens.concat();
        // Specific names first: "handwriting" must win over "hand". Words of up
        // to three letters must match a whole token ("pin" is inside "spinning").
        const NAMES: &[(Role, &[&str])] = &[
            (Role::SizeNwse, &["nwse", "dgn1", "diagonal1"]),
            (Role::SizeNesw, &["nesw", "dgn2", "diagonal2"]),
            (Role::SizeNs, &["sizens", "vert", "ns"]),
            (Role::SizeWe, &["sizewe", "horz", "horiz", "ew", "we"]),
            (Role::Move, &["sizeall", "move"]),
            (Role::Pen, &["handwriting", "nwpen", "pen"]),
            (
                Role::Unavailable,
                &["unavail", "forbidden", "notallowed", "no"],
            ),
            (
                Role::AppStarting,
                &["appstarting", "working", "background", "work"],
            ),
            (Role::Wait, &["busy", "wait", "loading"]),
            (Role::Help, &["help", "question"]),
            (Role::Crosshair, &["cross", "precision"]),
            (Role::Text, &["ibeam", "text", "beam"]),
            (Role::UpArrow, &["uparrow", "alternate", "up"]),
            (Role::Link, &["link", "hand"]),
            (Role::Pin, &["location", "pin"]),
            (Role::Person, &["person"]),
            (Role::Arrow, &["arrow", "normal", "pointer", "default"]),
        ];
        NAMES
            .iter()
            .find(|(_, words)| {
                words.iter().any(|w| {
                    if w.len() <= 3 {
                        tokens.contains(w)
                    } else {
                        joined.contains(w)
                    }
                })
            })
            .map(|(role, _)| *role)
    }
}
