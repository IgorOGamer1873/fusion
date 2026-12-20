use super::{Group, Item, Page, Row, Sheet, Value, lang};
use crate::options_ui::wrap;
use std::sync::Arc;

pub(super) const NAME: &str = "Graphics Benchmark";
pub(super) const ABOUT: &str = "Find the render distance, graphics API and GPU culling that suit this computer. Results stay on this computer.";

/// Longest line of a note under a row, in characters.
const NOTE_WIDTH: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchmarkPreset {
    Performance,
    Balanced,
    Quality,
}

impl BenchmarkPreset {
    fn name(self) -> &'static str {
        match self {
            Self::Performance => "Performance",
            Self::Balanced => "Balanced",
            Self::Quality => "Quality",
        }
    }

    fn agent_id(self) -> &'static str {
        match self {
            Self::Performance => "graphics-benchmark-apply-performance",
            Self::Balanced => "graphics-benchmark-apply-balanced",
            Self::Quality => "graphics-benchmark-apply-quality",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchmarkAction {
    Quick,
    Thorough,
    Apply(BenchmarkPreset),
    Undo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchmarkRow {
    Action(BenchmarkAction),
    Result(usize),
    Status,
    /// A line under a preset or a trial.
    Note(usize),
}

#[derive(Clone, Debug, Default)]
pub struct BenchmarkView {
    pub status: &'static str,
    /// Percent done while the one-time benchmark world is generating.
    pub progress: Option<u32>,
    pub can_start: bool,
    pub can_undo: bool,
    pub presets: Vec<BenchmarkPresetView>,
    pub results: Vec<BenchmarkResult>,
}

/// Why a preset has the render distance it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchmarkReason {
    /// The 1% low holds 60 FPS.
    Holds60,
    /// The 1% low holds 60 FPS and the average holds the display's refresh rate.
    HoldsRefresh { hz: u32 },
    /// The display's refresh rate can't be held on average.
    RefreshUnreachable { hz: u32 },
    /// Even the lowest render distance can't hold 60 FPS.
    FastestBelow60,
}

#[derive(Clone, Debug)]
pub struct BenchmarkPresetView {
    pub preset: BenchmarkPreset,
    pub render_distance: u32,
    /// The graphics API's name, as the settings show it.
    pub api: String,
    /// `auto`, `on` or `off`.
    pub gpu_culling: &'static str,
    pub reason: BenchmarkReason,
    /// Beyond the distances the benchmark measured.
    pub estimated: bool,
    /// What applying changes, from the settings now; empty when they already match.
    pub changes: Vec<BenchmarkChange>,
}

#[derive(Clone, Debug)]
pub struct BenchmarkResult {
    pub api: String,
    pub render_distance: u32,
    pub gpu_culling: &'static str,
    pub outcome: BenchmarkOutcome,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchmarkLimit {
    Cpu,
    Gpu,
    Even,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BenchmarkComparison {
    Chosen,
    NoDifference,
    Slower,
}

#[derive(Clone, Debug)]
pub enum BenchmarkOutcome {
    Pending,
    Failed(&'static str),
    Measured {
        average: f64,
        average_range: [f64; 2],
        low: f64,
        low_range: [f64; 2],
        stutters: u32,
        limit: BenchmarkLimit,
        /// A language key naming the slowest scene.
        worst_scene: &'static str,
        comparison: Option<BenchmarkComparison>,
    },
}

#[derive(Clone, Debug)]
pub struct BenchmarkChange {
    pub setting: &'static str,
    pub before: String,
    pub after: String,
}

/// One plain sentence on what a preset is for.
fn reason(preset: &BenchmarkPresetView) -> String {
    let text = match (preset.reason, preset.preset) {
        (BenchmarkReason::FastestBelow60, _) => lang::get(
            "Even the shortest view can't reach 60 FPS here. This is the smoothest this PC can do.",
        ),
        (BenchmarkReason::HoldsRefresh { hz }, _) => lang::tr(
            "Smooth on your %s Hz screen, and never below 60 FPS.",
            &[&hz.to_string()],
        ),
        (BenchmarkReason::RefreshUnreachable { hz }, _) => lang::tr(
            "Your %s Hz screen is too fast to match, so this is the smoothest setting.",
            &[&hz.to_string()],
        ),
        (BenchmarkReason::Holds60, BenchmarkPreset::Quality) => {
            lang::get("Sees as far as possible while staying above 60 FPS.")
        }
        (BenchmarkReason::Holds60, _) => {
            lang::get("Smoothest play: a short view, always above 60 FPS.")
        }
    };
    if preset.estimated {
        lang::tr("%s Estimated, not measured.", &[&text])
    } else {
        text
    }
}

fn culling(mode: &str) -> String {
    lang::get(match mode {
        "on" => "GPU culling on",
        "off" => "GPU culling off",
        _ => "GPU culling auto",
    })
}

/// "Vulkan · 16 chunks", with the culling setting when the trial chose one.
fn trial_name(result: &BenchmarkResult) -> String {
    let name = lang::tr(
        "%s · Render Distance %s",
        &[&result.api, &result.render_distance.to_string()],
    );
    if result.gpu_culling == "auto" {
        name
    } else {
        lang::tr("%s · %s", &[&name, &culling(result.gpu_culling)])
    }
}

fn range(fps: f64, range: [f64; 2]) -> String {
    if (range[1] - range[0]).abs() < 0.5 {
        format!("{fps:.0}")
    } else {
        format!("{fps:.0} ({:.0}–{:.0})", range[0], range[1])
    }
}

pub(super) fn sheet(view: &Arc<BenchmarkView>) -> Sheet<Page, Item> {
    use BenchmarkAction::*;
    let action = |which, name: String, help: String, id, live| {
        let mut row = Row::new(
            Item::Benchmark(BenchmarkRow::Action(which)),
            name,
            Value::Press,
        )
        .about(help)
        .live(live);
        row.agent_id = Some(id);
        row
    };
    let status = match view.progress {
        Some(percent) => lang::tr(
            "%s (%s%%)",
            &[&lang::get(view.status), &percent.to_string()],
        ),
        None => lang::get(view.status),
    };
    let controls = vec![
        Row::new(
            Item::Benchmark(BenchmarkRow::Status),
            lang::get("Benchmark status"),
            Value::Read(status),
        ),
        action(
            Quick,
            lang::get("Find my best settings"),
            lang::get(
                "Measures a few render distances and each graphics API, and finishes in about a minute once the benchmark world exists.",
            ),
            "graphics-benchmark-quick",
            view.can_start,
        ),
        action(
            Thorough,
            lang::get("Run thorough benchmark"),
            lang::get(
                "Measures more render distances up to 64, repeats each measurement and also compares GPU culling. This takes a few minutes.",
            ),
            "graphics-benchmark-thorough",
            view.can_start,
        ),
        action(
            Undo,
            lang::get("Undo benchmark settings"),
            lang::get("Restore the settings from before the last preset was applied."),
            "graphics-benchmark-undo",
            view.can_undo,
        ),
    ];
    let mut groups = Vec::new();
    let mut presets = Vec::new();
    for (i, preset) in view.presets.iter().enumerate() {
        let changes = if preset.changes.is_empty() {
            lang::get("These are already your settings.")
        } else {
            let list: Vec<String> = preset
                .changes
                .iter()
                .map(|c| lang::tr("%s: %s → %s", &[&lang::get(c.setting), &c.before, &c.after]))
                .collect();
            lang::tr(
                "Changes only %s. A different graphics API takes effect the next time you start Horizon.",
                &[&list.join(", ")],
            )
        };
        let name = lang::tr(
            "%s: Render Distance %s",
            &[
                &lang::get(preset.preset.name()),
                &preset.render_distance.to_string(),
            ],
        );
        presets.push(action(
            Apply(preset.preset),
            name,
            changes,
            preset.preset.agent_id(),
            view.can_start && !preset.changes.is_empty(),
        ));
        for line in wrap(&reason(preset), NOTE_WIDTH) {
            presets.push(
                Row::new(Item::Benchmark(BenchmarkRow::Note(i)), line, Value::Note).live(false),
            );
        }
    }
    let mut results = Vec::new();
    for (i, result) in view.results.iter().enumerate() {
        let (value, details): (String, Vec<String>) = match &result.outcome {
            BenchmarkOutcome::Pending => (lang::get("Measuring…"), Vec::new()),
            BenchmarkOutcome::Failed(reason) => (lang::get(reason), Vec::new()),
            BenchmarkOutcome::Measured {
                average,
                average_range,
                low,
                low_range,
                stutters,
                limit,
                worst_scene,
                comparison,
            } => {
                let limit = match limit {
                    BenchmarkLimit::Cpu => lang::get("Held back by the processor"),
                    BenchmarkLimit::Gpu => lang::get("Held back by the graphics card"),
                    BenchmarkLimit::Even => lang::get("Processor and graphics card evenly loaded"),
                    BenchmarkLimit::Unknown => String::new(),
                };
                let mut parts = vec![
                    lang::tr(
                        "Average %s FPS, dips to %s FPS",
                        &[&range(*average, *average_range), &range(*low, *low_range)],
                    ),
                    if *stutters == 0 {
                        lang::get("No stutters")
                    } else {
                        lang::tr("%s stutters", &[&stutters.to_string()])
                    },
                    limit,
                    lang::tr("Slowest in: %s", &[&lang::get(worst_scene)]),
                ];
                parts.push(match comparison {
                    Some(BenchmarkComparison::Chosen) => lang::get("Best of the APIs tried"),
                    Some(BenchmarkComparison::NoDifference) => {
                        lang::get("Same speed as the best (no measurable difference)")
                    }
                    Some(BenchmarkComparison::Slower) => lang::get("Slower than the best"),
                    None => String::new(),
                });
                parts.retain(|part| !part.is_empty());
                (lang::tr("%s FPS", &[&format!("{average:.0}")]), parts)
            }
        };
        results.push(
            Row::new(
                Item::Benchmark(BenchmarkRow::Result(i)),
                trial_name(result),
                Value::Read(value),
            )
            .about(details.join(". ")),
        );
        for line in details.iter().flat_map(|line| wrap(line, NOTE_WIDTH)) {
            results.push(
                Row::new(Item::Benchmark(BenchmarkRow::Note(i)), line, Value::Note).live(false),
            );
        }
    }
    groups.push(Group {
        name: "Benchmark controls",
        rows: controls,
    });
    if !presets.is_empty() {
        presets.insert(
            0,
            Row::new(
                Item::Benchmark(BenchmarkRow::Note(usize::MAX)),
                lang::get("Pick one. A longer view shows more world but is harder on your PC."),
                Value::Note,
            )
            .live(false),
        );
        groups.push(Group {
            name: "Recommended settings",
            rows: presets,
        });
    }
    if !results.is_empty() {
        groups.push(Group {
            name: "How each test went",
            rows: results,
        });
    }
    Sheet {
        id: Page::Benchmark,
        name: lang::get(NAME),
        about: lang::get(ABOUT),
        warning: None,
        groups,
        listed: true,
        heading: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(preset: BenchmarkPreset, changes: usize) -> BenchmarkPresetView {
        BenchmarkPresetView {
            preset,
            render_distance: 40,
            api: "Vulkan".into(),
            gpu_culling: "auto",
            reason: BenchmarkReason::Holds60,
            estimated: false,
            changes: (0..changes)
                .map(|_| BenchmarkChange {
                    setting: "Render Distance",
                    before: "12".into(),
                    after: "40".into(),
                })
                .collect(),
        }
    }

    #[test]
    fn each_preset_is_an_apply_row_that_is_live_only_when_it_changes_something() {
        let view = Arc::new(BenchmarkView {
            can_start: true,
            presets: vec![
                preset(BenchmarkPreset::Quality, 1),
                preset(BenchmarkPreset::Balanced, 0),
            ],
            ..BenchmarkView::default()
        });
        let sheet = sheet(&view);
        let live = |p| {
            sheet
                .groups
                .iter()
                .flat_map(|g| &g.rows)
                .find(|r| r.id == Item::Benchmark(BenchmarkRow::Action(BenchmarkAction::Apply(p))))
                .map(|r| r.live)
        };
        assert_eq!(live(BenchmarkPreset::Quality), Some(true));
        assert_eq!(live(BenchmarkPreset::Balanced), Some(false));
        assert_eq!(live(BenchmarkPreset::Performance), None);
    }

    #[test]
    fn a_long_trial_is_a_short_row_with_its_details_in_notes() {
        let view = Arc::new(BenchmarkView {
            results: vec![BenchmarkResult {
                api: "DirectX 12".into(),
                render_distance: 16,
                gpu_culling: "off",
                outcome: BenchmarkOutcome::Measured {
                    average: 92.0,
                    average_range: [88.0, 95.0],
                    low: 61.0,
                    low_range: [58.0, 63.0],
                    stutters: 3,
                    limit: BenchmarkLimit::Gpu,
                    worst_scene: "Particles and weather",
                    comparison: Some(BenchmarkComparison::NoDifference),
                },
            }],
            ..BenchmarkView::default()
        });
        let sheet = sheet(&view);
        let rows: Vec<_> = sheet.groups.last().unwrap().rows.iter().collect();
        assert!(rows[0].name.chars().count() <= 52, "{}", rows[0].name);
        assert!(
            rows[1..]
                .iter()
                .all(|r| r.name.chars().count() <= NOTE_WIDTH)
        );
        let notes: String = rows[1..]
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(notes.contains("no measurable difference"), "{notes}");
        assert!(notes.contains("88–95"), "{notes}");
    }
}
