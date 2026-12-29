use crate::error::Result;
use crate::types::{RenderOptions, Rendered};

fn available(options: &RenderOptions) -> Option<f64> {
    options.max_width.filter(|&width| width > 0.0)
}

/// Draws a chart whose plot can be any width so that the whole diagram fits the width the host
/// has. What surrounds the plot (labels, a legend) is only known once it is drawn, so the plot
/// gives up the overflow and is drawn again. `narrow` tells the chart that it did not fit at
/// its own width, for a chart that then arranges itself differently.
pub fn fit_width(options: &RenderOptions, natural: f64, least: f64, draw: impl Fn(f64, bool) -> Result<Rendered>) -> Result<Rendered> {
    let result = draw(natural, false)?;
    let Some(available) = available(options).filter(|&available| result.width > available) else { return Ok(result) };
    let floor = least.min(natural);
    let mut plot = natural;
    let mut result = draw(plot, true)?;
    for _ in 0..3 {
        if result.width <= available || plot <= floor {
            break;
        }
        plot = floor.max(plot - (result.width - available));
        result = draw(plot, true)?;
    }
    Ok(result)
}

/// The width a title may take before it wraps.
pub fn title_room(options: &RenderOptions) -> f64 {
    available(options).map_or(4000.0, |width| (width - 2.0 * options.padding.unwrap_or(8.0)).max(80.0))
}

/// For a chart that is drawn to a set width: its own, or the host's when that is smaller.
/// `around` is what the chart adds outside that width.
pub fn cap_width(options: &RenderOptions, natural: f64, least: f64, around: f64) -> f64 {
    available(options).map_or(natural, |width| least.min(natural).max(natural.min(width - around)))
}

const BREAKPOINT: f64 = 640.0;

/// For a diagram that can run across or down: draws it across, and down instead when the host
/// allows it, the width it has is under the breakpoint, across does not fit, and down is narrower.
pub fn turn_to_fit(options: &RenderOptions, draw: impl Fn(bool) -> Result<Rendered>) -> Result<Rendered> {
    let across = draw(false)?;
    let breakpoint = options.direction_breakpoint.filter(|&width| width > 0.0).unwrap_or(BREAKPOINT);
    let turns = available(options).is_some_and(|width| across.width > width && width < breakpoint);
    if options.auto_direction == Some(false) || !turns {
        return Ok(across);
    }
    let down = draw(true)?;
    Ok(if down.width < across.width { down } else { across })
}

pub fn runs_across(direction: Option<&str>) -> bool {
    matches!(direction, Some("LR" | "RL"))
}

/// Draws a diagram with room to spare, and tightly instead when that does not fit the width the
/// host has and tight is narrower.
pub fn tighten(options: &RenderOptions, draw: impl Fn(bool) -> Result<Rendered>) -> Result<Rendered> {
    let loose = draw(false)?;
    if available(options).is_none_or(|width| loose.width <= width) {
        return Ok(loose);
    }
    let tight = draw(true)?;
    Ok(if tight.width < loose.width { tight } else { loose })
}
