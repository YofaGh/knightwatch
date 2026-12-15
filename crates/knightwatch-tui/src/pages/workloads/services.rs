use ratatui::{
    layout::Constraint,
    style::{Color, Style},
    text::{Line, Span},
};

use kw_types::systemd::{
    ServiceAction, SystemdSnapshot, UnitActiveState, UnitLoadState, UnitSnapshot, UnitType,
};
use kw_utils::{conv::u64_to_f64_lossy, format_bytes};

use super::containers::{field, text};
use crate::{
    actions::{Action, ActionItem},
    attention::unit_problem,
    widgets::{Column, TableRow, one_line, theme},
};

/// Longest name, description or path the detail repeats on its own lines.
const TEXT_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StateFilter {
    #[default]
    All,
    Active,
    Inactive,
    Failed,
}

impl StateFilter {
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Active,
            Self::Active => Self::Inactive,
            Self::Inactive => Self::Failed,
            Self::Failed => Self::All,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Active => "active",
            Self::Inactive => "inactive",
            Self::Failed => "failed",
        }
    }

    const fn matches(self, state: &UnitActiveState) -> bool {
        matches!(
            (self, state),
            (Self::All, _)
                | (Self::Active, UnitActiveState::Active)
                | (Self::Inactive, UnitActiveState::Inactive)
                | (Self::Failed, UnitActiveState::Failed)
        )
    }
}

/// Starts on `Service`: most of a machine's units are devices and mounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TypeFilter {
    All,
    #[default]
    Service,
    Socket,
    Target,
    Timer,
    Mount,
    Device,
}

impl TypeFilter {
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Service,
            Self::Service => Self::Socket,
            Self::Socket => Self::Target,
            Self::Target => Self::Timer,
            Self::Timer => Self::Mount,
            Self::Mount => Self::Device,
            Self::Device => Self::All,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Service => "service",
            Self::Socket => "socket",
            Self::Target => "target",
            Self::Timer => "timer",
            Self::Mount => "mount",
            Self::Device => "device",
        }
    }

    /// `Other` unit types only show under `All`.
    const fn matches(self, kind: &UnitType) -> bool {
        matches!(
            (self, kind),
            (Self::All, _)
                | (Self::Service, UnitType::Service)
                | (Self::Socket, UnitType::Socket)
                | (Self::Target, UnitType::Target)
                | (Self::Timer, UnitType::Timer)
                | (Self::Mount, UnitType::Mount)
                | (Self::Device, UnitType::Device)
        )
    }
}

pub fn columns(wide: bool) -> Vec<Column> {
    let col = |title, width, right| Column {
        title,
        width,
        right,
    };
    let mut columns = vec![col("Unit", Constraint::Fill(1), false)];
    if wide {
        columns.push(col("Description", Constraint::Fill(1), false));
    }
    columns.push(col("State", Constraint::Length(12), false));
    columns.push(col("Memory", Constraint::Length(9), true));
    if wide {
        columns.push(col("Restarts", Constraint::Length(8), true));
    }
    columns
}

/// `needle` is already lowercase.
fn shown(u: &UnitSnapshot, needle: &str, state: StateFilter, kind: TypeFilter) -> bool {
    state.matches(&u.active_state)
        && kind.matches(&u.unit_type)
        && (needle.is_empty()
            || u.unit_name.to_lowercase().contains(needle)
            || u.description.to_lowercase().contains(needle))
}

/// Whether any unit would show, without building rows.
pub fn any_shown(
    units: &[UnitSnapshot],
    search: &str,
    state: StateFilter,
    kind: TypeFilter,
) -> bool {
    let needle = search.to_lowercase();
    units.iter().any(|u| shown(u, &needle, state, kind))
}

/// The line under the summary: the filters, and failed units they hide. Counted
/// from the units, so it cannot disagree with the rows.
pub fn filter_line(
    units: &[UnitSnapshot],
    search: &str,
    state: StateFilter,
    kind: TypeFilter,
) -> Line<'static> {
    let needle = search.to_lowercase();
    let hidden = units
        .iter()
        .filter(|u| unit_problem(u).is_some() && !shown(u, &needle, state, kind))
        .count();
    let mut spans = vec![Span::styled(
        format!("type: {}   state: {}", kind.label(), state.label()),
        Style::default().fg(theme::TEXT_DIM),
    )];
    if hidden > 0 {
        spans.push(Span::styled(
            format!("   {hidden} failed hidden by filter"),
            Style::default().fg(theme::DANGER),
        ));
    }
    Line::from(spans)
}

/// Matching units, failed ones first, otherwise in the server's order.
pub fn rows(
    units: &[UnitSnapshot],
    search: &str,
    state: StateFilter,
    kind: TypeFilter,
    wide: bool,
) -> Vec<TableRow> {
    let needle = search.to_lowercase();
    let mut rows: Vec<TableRow> = units
        .iter()
        .filter(|u| shown(u, &needle, state, kind))
        .map(|u| {
            let memory = u
                .memory_bytes
                .map_or_else(|| "--".to_string(), format_bytes);
            // The state is a word in the narrow list too, so a failure never rests on color.
            let state = u.active_state.as_str().to_string();
            let cells = if wide {
                vec![
                    u.unit_name.clone(),
                    u.description.clone(),
                    state,
                    memory,
                    or_dashes(u.restart_count, |n| n.to_string()),
                ]
            } else {
                vec![u.unit_name.clone(), state, memory]
            };
            TableRow {
                key: u.unit_name.clone(),
                cells,
                problem: unit_problem(u).is_some(),
                indent: false,
            }
        })
        .collect();
    rows.sort_by_key(|r| !r.problem);
    rows
}

const fn active_color(state: &UnitActiveState) -> Color {
    match state {
        UnitActiveState::Active => theme::SUCCESS,
        UnitActiveState::Reloading
        | UnitActiveState::Refreshing
        | UnitActiveState::Activating
        | UnitActiveState::Deactivating
        | UnitActiveState::Maintenance => theme::WARNING,
        UnitActiveState::Inactive => theme::TEXT_MUTED,
        UnitActiveState::Failed => theme::DANGER,
    }
}

/// Load problems are not the failed state the lists mark red, so they only warn.
const fn load_color(state: &UnitLoadState) -> Color {
    match state {
        UnitLoadState::Loaded => theme::SUCCESS,
        UnitLoadState::Masked => theme::TEXT_MUTED,
        UnitLoadState::NotFound | UnitLoadState::BadSetting | UnitLoadState::Error => {
            theme::WARNING
        }
    }
}

fn format_cpu_ns(ns: u64) -> String {
    let secs = u64_to_f64_lossy(ns) / 1_000_000_000.0;
    if secs >= 1.0 {
        format!("{secs:.2}s")
    } else {
        format!("{:.0}ms", secs * 1000.0)
    }
}

fn or_dashes<T>(value: Option<T>, show: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| "--".to_string(), show)
}

pub fn detail(u: &UnitSnapshot) -> Vec<Line<'static>> {
    let restart_color = if u.restart_count.is_some_and(|n| n > 0) {
        theme::WARNING
    } else {
        theme::TEXT
    };
    vec![
        Line::styled(
            one_line(&u.description, TEXT_CHARS),
            Style::default().fg(theme::TEXT_DIM),
        ),
        text("Type", one_line(&u.unit_type.to_string(), TEXT_CHARS)),
        field(
            "State",
            vec![
                Span::styled(
                    u.active_state.as_str(),
                    Style::default().fg(active_color(&u.active_state)),
                ),
                Span::raw(format!("  {}", one_line(&u.sub_state, TEXT_CHARS))),
            ],
        ),
        field(
            "Load",
            vec![Span::styled(
                one_line(&u.load_state.to_string(), TEXT_CHARS),
                Style::default().fg(load_color(&u.load_state)),
            )],
        ),
        text("PID", or_dashes(u.main_pid, |p| p.to_string())),
        text("Memory", or_dashes(u.memory_bytes, format_bytes)),
        text("CPU time", or_dashes(u.cpu_usage_ns, format_cpu_ns)),
        field(
            "Restarts",
            vec![Span::styled(
                or_dashes(u.restart_count, |n| n.to_string()),
                Style::default().fg(restart_color),
            )],
        ),
        text(
            "Since",
            or_dashes(u.since.as_deref(), |s| one_line(s, TEXT_CHARS)),
        ),
        text(
            "Path",
            or_dashes(u.fragment_path.as_deref(), |s| one_line(s, TEXT_CHARS)),
        ),
    ]
}

/// Stop and restart interrupt a unit, so they ask first.
pub fn actions(u: &UnitSnapshot) -> Vec<ActionItem> {
    [
        ('a', "Start", false, ServiceAction::Start),
        ('s', "Stop", true, ServiceAction::Stop),
        ('r', "Restart", true, ServiceAction::Restart),
        ('l', "Reload", false, ServiceAction::Reload),
    ]
    .into_iter()
    .map(|(key, label, risky, kind)| ActionItem {
        key,
        label,
        risky,
        action: Action::Service {
            unit: u.unit_name.clone(),
            kind,
        },
    })
    .collect()
}

pub fn summary(s: &SystemdSnapshot) -> Line<'static> {
    let color = if s.failed_count > 0 {
        theme::DANGER
    } else {
        theme::TEXT_DIM
    };
    Line::from(vec![
        Span::raw(format!(
            "{} active   {} inactive   ",
            s.active_count, s.inactive_count
        )),
        Span::styled(
            format!("{} failed", s.failed_count),
            Style::default().fg(color),
        ),
    ])
}

#[cfg(test)]
#[path = "services_tests.rs"]
mod tests;
