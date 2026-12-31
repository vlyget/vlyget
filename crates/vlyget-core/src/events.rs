//! How the core says what it's doing.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Something started, such as "Unpacking".
    Step(String),
    /// Of the current step, in bytes.
    Progress { done: u64, total: u64 },
    /// Something the user should know, although it carries on.
    Warning(String),
}

pub trait Observer {
    fn event(&mut self, event: Event);

    /// Asked before each change. If it's false, everything so far is undone.
    fn carry_on(&mut self) -> bool {
        true
    }
}

/// Doesn't tell anyone.
pub struct Silent;

impl Observer for Silent {
    fn event(&mut self, _: Event) {}
}

impl dyn Observer + '_ {
    pub fn step(&mut self, text: impl Into<String>) {
        self.event(Event::Step(text.into()));
    }
    pub fn warn(&mut self, text: impl Into<String>) {
        self.event(Event::Warning(text.into()));
    }
}
