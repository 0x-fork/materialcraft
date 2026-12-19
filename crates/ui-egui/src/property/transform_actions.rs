//! Rotate, mirror and scale the displayed output of a node with a 2×2 transform matrix.

use crate::{MaterialCraftApp, i18n::tr};
use craft_ui::buttons::Button;
use craft_ui::contract::{Show as _, ShowContainer as _};
use craft_ui::layout_components::Row;
use egui::Ui;
use materialcraft_engine::core::{NodeId, Value};
use serde_json::json;

/// One action in output space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    QuarterTurnClockwise,
    HalfTurn,
    QuarterTurnCounterClockwise,
    /// Stretch the width and height by these factors (2 doubles the drawn size)
    Stretch(f32, f32),
    MirrorHorizontal,
    MirrorVertical,
}

/// SBS stores columns consecutively. The sampler maps (x, y) to (a·x + c·y, b·x + d·y).
fn product([a, b, c, d]: [f32; 4], [p, q, r, s]: [f32; 4]) -> [f32; 4] {
    [a * p + c * q, b * p + d * q, a * r + c * s, b * r + d * s]
}

/// The matrix that maps output positions to input positions for `action`.
fn sampling(action: Action) -> [f32; 4] {
    match action {
        // Keep the zeroes exact so a quarter turn still takes the axis-aligned sampling path
        Action::QuarterTurnClockwise => [0.0, -1.0, 1.0, 0.0],
        Action::HalfTurn => [-1.0, 0.0, 0.0, -1.0],
        Action::QuarterTurnCounterClockwise => [0.0, 1.0, -1.0, 0.0],
        // Drawing larger samples a smaller area, so the sampling matrix divides
        Action::Stretch(width, height) => [1.0 / width, 0.0, 0.0, 1.0 / height],
        Action::MirrorHorizontal => [-1.0, 0.0, 0.0, 1.0],
        Action::MirrorVertical => [1.0, 0.0, 0.0, -1.0],
    }
}

/// For each output position p, sample the previous result at A · p, giving M · (A · p).
pub(crate) fn apply(action: Action, matrix: [f32; 4]) -> [f32; 4] {
    product(matrix, sampling(action))
}

/// The action buttons under a transform matrix row. A click writes the combined matrix through `graph.node.param`.
pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, node: NodeId, parameter: &str, current: &Value) {
    let Some(matrix) = current.as_vec4().filter(|_| matches!(current, Value::Float4(_))) else { return };
    let mut picked = None;
    let mut buttons = |ui: &mut Ui, actions: &[(&'static str, Action)]| {
        let _ = Row::new().show(ui, |ui, _| {
            for (label, action) in actions {
                if Button::new(tr(label)).show(ui).clicked() {
                    picked = Some(*action);
                }
            }
        });
    };
    buttons(
        ui,
        &[
            ("Rotate 90° clockwise", Action::QuarterTurnClockwise),
            ("Rotate 180°", Action::HalfTurn),
            ("Rotate 90° counter-clockwise", Action::QuarterTurnCounterClockwise),
        ],
    );
    buttons(ui, &[("Mirror horizontally", Action::MirrorHorizontal), ("Mirror vertically", Action::MirrorVertical)]);
    buttons(ui, &[("Twice the size", Action::Stretch(2.0, 2.0)), ("Half the size", Action::Stretch(0.5, 0.5))]);
    if let Some(action) = picked {
        let [a, b, c, d] = apply(action, matrix);
        // Each click is its own undo step, even on the same matrix
        let _ = crate::edit_commit::run_alone(app, "graph.node.param", json!({"id": node.0, "param": parameter, "value": {"t": "float4", "v": [a, b, c, d]}}));
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, apply};

    const IDENTITY: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

    fn close(left: [f32; 4], right: [f32; 4]) -> bool {
        left.iter().zip(right).all(|(l, r)| (l - r).abs() < 1e-5)
    }

    #[test]
    fn turns_and_mirrors_act_on_the_displayed_pixels() {
        use materialcraft_engine::{
            core::{OutputFormat, Value},
            image::Image,
            nodes::{CookContext, find},
        };
        use std::collections::BTreeMap;

        let transform = find("transformation").unwrap();
        let source = Image::gray(4, 4, |x, y| (4 * y + x) as f32 / 16.0);
        let render = |matrix| {
            let params = BTreeMap::from([("matrix".into(), Value::Float4(matrix)), ("filtering".into(), Value::Enum(1))]);
            (transform.cook)(&CookContext {
                w: 4,
                h: 4,
                seed: 0,
                format: OutputFormat::F32,
                tile: false,
                inputs: &[Some(source.clone())],
                input_formats: &[OutputFormat::F32],
                params: &params,
                resource: &|_| None,
                vars: &BTreeMap::new(),
            })
            .unwrap()
            .remove(0)
        };

        // Swapping the axes and scaling just one makes the order of composition observable
        let matrix = [0.0, 1.0, 0.5, 0.0];
        let before = render(matrix);
        let horizontal = render(apply(Action::MirrorHorizontal, matrix));
        let vertical = render(apply(Action::MirrorVertical, matrix));
        let clockwise = render(apply(Action::QuarterTurnClockwise, matrix));
        let counter = render(apply(Action::QuarterTurnCounterClockwise, matrix));
        for y in 0..4 {
            for x in 0..4 {
                assert_eq!(horizontal.get_gray(x, y, false), before.get_gray(3 - x, y, false));
                assert_eq!(vertical.get_gray(x, y, false), before.get_gray(x, 3 - y, false));
                assert_eq!(clockwise.get_gray(x, y, false), before.get_gray(y, 3 - x, false));
                assert_eq!(counter.get_gray(x, y, false), before.get_gray(3 - y, x, false));
            }
        }
        let full_turn = (0..4).fold(matrix, |m, _| apply(Action::QuarterTurnClockwise, m));
        assert_eq!(full_turn, matrix, "four turns retain exact axis alignment");
    }

    #[test]
    fn actions_combine_with_the_current_matrix() {
        // Two quarter turns make a half turn, and a half turn twice is the identity again
        let quarter = apply(Action::QuarterTurnClockwise, IDENTITY);
        assert!(close(apply(Action::QuarterTurnClockwise, quarter), apply(Action::HalfTurn, IDENTITY)));
        assert!(close(apply(Action::HalfTurn, apply(Action::HalfTurn, IDENTITY)), IDENTITY));

        // A mirror undoes itself; a stretch is undone by its inverse
        assert!(close(apply(Action::MirrorHorizontal, apply(Action::MirrorHorizontal, quarter)), quarter));
        assert!(close(apply(Action::Stretch(0.5, 0.5), apply(Action::Stretch(2.0, 2.0), quarter)), quarter));

        // Drawing twice as large shrinks the sampled area: the matrix entries halve
        let doubled = apply(Action::Stretch(2.0, 2.0), IDENTITY);
        assert!(doubled[0] < IDENTITY[0] && doubled[3] < IDENTITY[3]);
    }
}
