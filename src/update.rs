//! Finds out whether there is a newer version of the app.
//!
//! GitHub is asked which release is the latest, and only when someone wants to know.
//! Nothing is sent along, and nothing is installed.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui;
use serde::Deserialize;

/// Where people get the app.
pub const PAGE: &str = "https://github.com/gothicpixie/thermal-picker/releases/latest";
#[cfg(not(phone))]
pub const LATEST: &str = "https://api.github.com/repos/gothicpixie/thermal-picker/releases/latest";

/// Gets what GitHub says about the latest release.
pub type Fetch = Arc<dyn Fn() -> Result<Vec<u8>, UpdateError> + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateError {
    Offline,
    NoAnswer,
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Offline => {
                "GitHub could not be reached. Check your internet connection and try again."
            }
            Self::NoAnswer => "GitHub did not say which version is the latest. Try again later.",
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    /// Of the running app.
    pub fn current() -> Self {
        Self::read(env!("CARGO_PKG_VERSION")).expect("Cargo.toml has three numbers")
    }

    fn read(text: &str) -> Option<Self> {
        let numbers: Option<Vec<u32>> = text.split('.').map(|part| part.parse().ok()).collect();
        Some(Self(numbers?.try_into().ok()?))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: Version,
    pub changes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    NotAsked,
    Asking,
    Latest,
    Newer(Release),
    Failed(UpdateError),
}

pub struct Updates {
    fetch: Fetch,
    state: State,
    answer: Option<Receiver<Result<Vec<u8>, UpdateError>>>,
}

impl Updates {
    pub fn new(fetch: Fetch) -> Self {
        Self {
            fetch,
            state: State::NotAsked,
            answer: None,
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn newer(&self) -> Option<&Release> {
        match &self.state {
            State::Newer(release) => Some(release),
            _ => None,
        }
    }

    /// The answer takes a moment.
    pub fn ask(&mut self, ctx: &egui::Context) {
        if self.answer.is_some() {
            return;
        }
        let (send, answer) = mpsc::channel();
        let (fetch, ctx) = (self.fetch.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = send.send(fetch()); // Nobody waits for it once the app closes.
            ctx.request_repaint();
        });
        self.answer = Some(answer);
        self.state = State::Asking;
    }

    /// Whether the answer just came.
    pub fn receive(&mut self) -> bool {
        let Some(answer) = &self.answer else {
            return false;
        };
        let answer = match answer.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(UpdateError::NoAnswer),
        };
        self.answer = None;
        let release = answer.and_then(|answer| read(&answer).ok_or(UpdateError::NoAnswer));
        self.state = match release {
            Ok(release) if release.version > Version::current() => State::Newer(release),
            Ok(_) => State::Latest,
            Err(error) => State::Failed(error),
        };
        true
    }
}

pub fn read(answer: &[u8]) -> Option<Release> {
    #[derive(Deserialize)]
    struct Answer {
        tag_name: String,
        body: Option<String>,
    }
    let answer: Answer = serde_json::from_slice(answer).ok()?;
    Some(Release {
        version: Version::read(answer.tag_name.strip_prefix('v')?)?,
        changes: changes(&answer.body.unwrap_or_default()),
    })
}

/// The list in the notes about a release. What is around it says how to install the
/// app, which the download page says too.
fn changes(notes: &str) -> Vec<String> {
    const MOST: usize = 12;
    let mut changes: Vec<String> = Vec::new();
    let mut is_in_list = false;
    for line in notes.lines() {
        if let Some(change) = line.strip_prefix("- ") {
            changes.push(change.trim().into());
            is_in_list = true;
        } else if is_in_list
            && line.starts_with(' ')
            && let Some(change) = changes.last_mut()
        {
            *change = format!("{change} {}", line.trim());
        } else {
            is_in_list = false;
        }
    }
    changes.truncate(MOST);
    changes
        .iter()
        .map(|change| without_markup(change))
        .collect()
}

/// Leaves out the addresses of links and the signs for bold text and code.
fn without_markup(text: &str) -> String {
    let (mut plain, mut rest) = (String::new(), text);
    while let Some((before, link)) = rest.split_once('[') {
        plain += before;
        let parts = link.split_once("](");
        let parts = parts.and_then(|(name, after)| Some((name, after.split_once(')')?.1)));
        if let Some((name, after)) = parts {
            plain += name;
            rest = after;
        } else {
            plain.push('[');
            rest = link;
        }
    }
    (plain + rest).replace("**", "").replace('`', "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_number() {
        let version = |text| Version::read(text).unwrap();
        assert!(version("0.10.0") > version("0.9.9"));
        assert!(version("1.0.0") > version("0.99.0"));
        assert!(version("0.7.1") > version("0.7.0"));
        assert_eq!(version("0.7.0").to_string(), "0.7.0");
        for text in ["", "1", "1.2", "1.2.3.4", "1.2.x", "1.2.3-beta", "1.2.-3"] {
            assert_eq!(Version::read(text), None, "{text}");
        }
    }

    #[test]
    fn answers_are_read() {
        let answer = r#"{ "url": "x", "tag_name": "v1.2.3", "body": "First.\r\n\r\n- **One**
  and more of [it](https://example.com/a).\r\n- Two [sic] `b`\r\n\r\nGet\n  the - file.\n" }"#;
        // A line cannot end inside a JSON text.
        let answer = answer.replace("\n  and", "\\r\\n  and");
        let release = read(answer.as_bytes()).unwrap();
        assert_eq!(release.version, Version([1, 2, 3]));
        assert_eq!(release.changes, ["One and more of it.", "Two [sic] b"]);

        let no_notes = read(br#"{ "tag_name": "v1.2.3", "body": null }"#).unwrap();
        assert!(no_notes.changes.is_empty());
        for bad in ["", "<html>", "{}", r#"{ "tag_name": "nightly" }"#, "[]"] {
            assert_eq!(read(bad.as_bytes()), None, "{bad}");
        }
    }
}
