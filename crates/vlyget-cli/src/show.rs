//! What the terminal shows. With `--json`, stdout gets one JSON object and nothing else.

use serde_json::{Map, Value, json};
use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use vlyget_core::{Error, Event, Kind, Observer, Result};

pub struct Screen {
    is_json: bool,
    is_quiet: bool,
    json: Map<String, Value>,
    warnings: Vec<String>,
    step: String,
    /// For when some of several things failed, but there's still more to say.
    pub failed: Option<Error>,
    /// What the progress says now, if there's any on the screen.
    percent: Option<u64>,
}

impl Screen {
    pub fn new(is_json: bool, is_quiet: bool) -> Self {
        Self {
            is_json,
            is_quiet,
            json: Map::new(),
            warnings: Vec::new(),
            step: String::new(),
            failed: None,
            percent: None,
        }
    }

    /// For people.
    pub fn say(&mut self, text: impl AsRef<str>) {
        self.clear_progress();
        if !self.is_json && !self.is_quiet {
            // Whoever reads this may have stopped listening, as with `| head`.
            let _ = writeln!(std::io::stdout(), "{}", text.as_ref());
        }
    }

    /// For scripts.
    pub fn set(&mut self, name: &str, value: Value) {
        self.json.insert(name.into(), value);
    }

    pub fn warn(&mut self, text: &str) {
        self.clear_progress();
        if self.warnings.iter().any(|warning| warning == text) {
            return; // it's the same for each app
        }
        self.warnings.push(text.into());
        if !self.is_json {
            eprintln!("Warning: {text}");
        }
    }

    /// What went wrong with one of several.
    pub fn problem(&mut self, name: &str, error: &Error) {
        self.clear_progress();
        if !self.is_json {
            eprintln!("\n{name}: {error}");
        }
    }

    /// Whether someone is there to answer.
    pub fn can_ask(&self) -> bool {
        !self.is_json && !self.is_quiet && std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
    }

    pub fn ask(&mut self, question: &str, is_yes_usual: bool) -> Result<bool> {
        if !self.can_ask() {
            return Err(Error::new(
                Kind::NeedsAnswer,
                "This needs your answer, and there's no interactive terminal to ask in.",
                "To carry on without asking, add --yes. To only see what would happen, add --dry-run.",
            ));
        }
        loop {
            print!("{question} [{}] ", if is_yes_usual { "Y/n" } else { "y/N" });
            let _ = std::io::stdout().flush();
            let mut answer = String::new();
            let count = std::io::stdin().read_line(&mut answer).unwrap_or(0);
            match answer.trim().to_lowercase().as_str() {
                _ if count == 0 => return Ok(false), // the end of the input, which isn't an answer
                "" => return Ok(is_yes_usual),
                "y" | "yes" => return Ok(true),
                "n" | "no" => return Ok(false),
                _ => {}
            }
        }
    }

    pub fn wait_for_enter(&self) {
        print!("\nPress Enter to close this window. ");
        let _ = std::io::stdout().flush();
        let _ = std::io::stdin().read_line(&mut String::new());
    }

    pub fn finish(&mut self, result: Result<()>) -> ExitCode {
        self.clear_progress();
        let result = result.and_then(|()| self.failed.take().map_or(Ok(()), Err));
        let code = result.as_ref().err().map_or(0, |error| error.kind.exit_code());
        if self.is_json {
            self.json.insert("ok".into(), result.is_ok().into());
            self.json.insert("warnings".into(), self.warnings.clone().into());
            if let Err(error) = &result {
                self.json.insert("error".into(), error_json(error));
            }
            let _ = writeln!(std::io::stdout(), "{}", Value::Object(std::mem::take(&mut self.json)));
        } else if let Err(error) = &result {
            eprintln!("{error}");
        }
        ExitCode::from(code as u8)
    }

    fn has_progress(&self) -> bool {
        !self.is_json && !self.is_quiet && std::io::stderr().is_terminal()
    }

    fn clear_progress(&mut self) {
        if self.percent.take().is_some() {
            eprint!("\r{:width$}\r", "", width = self.step.chars().count() + 8);
        }
    }
}

impl Observer for Screen {
    fn event(&mut self, event: Event) {
        match event {
            Event::Step(text) => {
                self.say(format!("{text}..."));
                self.step = text;
            }
            Event::Progress { done, total } if total > 0 && self.has_progress() => {
                let percent = done * 100 / total;
                if self.percent != Some(percent) {
                    self.percent = Some(percent);
                    eprint!("\r{} {percent:>3}%", self.step);
                }
            }
            Event::Progress { .. } => {}
            Event::Warning(text) => self.warn(&text),
        }
    }
}

pub fn error_json(error: &Error) -> Value {
    json!({ "code": error.kind.code(), "what": error.what, "changed": error.changed, "next": error.next })
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.0),
    }
}
