use crossterm::event::{KeyEvent, MouseEvent};
use ratatui::{Frame, layout::Rect};

use kw_types::Info;

pub mod events;
pub mod machine;
pub mod overview;
pub mod screens;
pub mod settings;
pub mod workloads;

use crate::{
    actions::Action,
    attention::Target,
    data::{Monitor, Store},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageId {
    Overview,
    Machine,
    Workloads,
    Screens,
    Events,
    Settings,
}

impl PageId {
    pub const ALL: [Self; 6] = [
        Self::Overview,
        Self::Machine,
        Self::Workloads,
        Self::Screens,
        Self::Events,
        Self::Settings,
    ];

    /// The page's key, which stays the same when other pages are hidden.
    pub const fn number(self) -> u8 {
        match self {
            Self::Overview => 1,
            Self::Machine => 2,
            Self::Workloads => 3,
            Self::Screens => 4,
            Self::Events => 5,
            Self::Settings => 6,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Machine => "Machine",
            Self::Workloads => "Workloads",
            Self::Screens => "Screens",
            Self::Events => "Events",
            Self::Settings => "Settings",
        }
    }

    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Overview => "Over",
            Self::Machine => "Mach",
            Self::Workloads => "Work",
            Self::Screens => "Scrn",
            Self::Events => "Evnt",
            Self::Settings => "Set",
        }
    }

    pub const fn visible(self, info: &Info) -> bool {
        match self {
            Self::Overview | Self::Events | Self::Settings => true,
            Self::Machine => Monitor::System.enabled(info),
            Self::Workloads => {
                Monitor::Processes.enabled(info)
                    || Monitor::Systemd.enabled(info)
                    || Monitor::Docker.enabled(info)
            }
            Self::Screens => Monitor::Screen.enabled(info),
        }
    }
}

/// What a page wants the app to do after a key or mouse event.
pub enum Outcome {
    Ignored,
    Handled,
    Run(Action),
    Confirm {
        title: &'static str,
        message: String,
        action: Action,
    },
    Goto(Target),
    OpenLogin,
}

/// What every page can read while handling input or drawing.
pub struct Ctx<'a> {
    pub store: &'a Store,
    pub can_act: bool,
}

/// A key and what it does, for the bottom line and the help overlay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hint(pub &'static str, pub &'static str);

pub trait Page {
    fn key(&mut self, key: KeyEvent, ctx: &Ctx) -> Outcome;
    fn mouse(&mut self, mouse: MouseEvent, ctx: &Ctx) -> Outcome;
    fn render(&mut self, frame: &mut Frame, area: Rect, ctx: &Ctx);
    /// Keys that work right now, for the bottom line.
    fn hints(&self, ctx: &Ctx) -> Vec<Hint>;
    /// Every key this page has, for the help overlay.
    fn help(&self) -> &'static [Hint];
    /// True while a field has focus: the page then gets every key but `Ctrl+C`.
    fn typing(&self) -> bool {
        false
    }
    /// Called once when the user moves to another page.
    fn leave(&mut self) {}
}
