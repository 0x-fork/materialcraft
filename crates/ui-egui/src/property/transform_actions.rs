//! Quick actions for a node's 2×2 transform matrix: rotate, stretch, mirror and scale. Each action combines with the
//! current matrix (`A · M`), so actions add up the way a user stacks them.

use crate::{MaterialCraftApp, i18n::tr};
use craft_ui::buttons::Button;
use craft_ui::contract::{Show as _, ShowContainer as _};
use craft_ui::layout_components::Row;
use egui::Ui;
use materialcraft_engine::core::{NodeId, Value};
use serde_json::json;

/// One action on a matrix stored row-major as `[a, b, c, d]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    /// Rotate by the angle in degrees; positive angles turn the image clockwise
    Rotate(f32),
    /// Stretch the width and height by these factors (2 doubles the drawn size)
    Stretch(f32, f32),
    MirrorHorizontal,
    MirrorVertical,
}

/// `[a, b, c, d]` times `[p, q, r, s]`, both row-major.
fn product([a, b, c, d]: [f32; 4], [p, q, r, s]: [f32; 4]) -> [f32; 4] {
    [a * p + b * r, a * q + b * s, c * p + d * r, c * q + d * s]
}

/// The matrix that maps output positions to input positions for `action`, and its inverse.
fn sampling(action: Action) -> ([f32; 4], [f32; 4]) {
    match action {
        Action::Rotate(degrees) => {
            let (sin, cos) = degrees.to_radians().sin_cos();
            ([cos, -sin, sin, cos], [cos, sin, -sin, cos])
        }
        // Drawing larger samples a smaller area, so the sampling matrix divides
        Action::Stretch(width, height) => ([1.0 / width, 0.0, 0.0, 1.0 / height], [width, 0.0, 0.0, height]),
        Action::MirrorHorizontal => ([-1.0, 0.0, 0.0, 1.0], [-1.0, 0.0, 0.0, 1.0]),
        Action::MirrorVertical => ([1.0, 0.0, 0.0, -1.0], [1.0, 0.0, 0.0, -1.0]),
    }
}

/// `matrix` after `action`. A sampling matrix (output to input, Transformation 2D) takes the action before it; a
/// forward matrix (shape to output, Text) is the inverse of a sampling one, so it takes the action's inverse after it.
pub(crate) fn apply(action: Action, matrix: [f32; 4], forward: bool) -> [f32; 4] {
    let (step, inverse) = sampling(action);
    if forward { product(matrix, inverse) } else { product(step, matrix) }
}

/// The action buttons under a transform matrix row. A click writes the combined matrix through `graph.node.param`.
/// `forward` says the node draws through the matrix (Text) instead of sampling through it.
pub(crate) fn show(app: &mut MaterialCraftApp, ui: &mut Ui, node: NodeId, parameter: &str, current: &Value, forward: bool) {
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
        &[("Rotate 90° clockwise", Action::Rotate(90.0)), ("Rotate 180°", Action::Rotate(180.0)), ("Rotate 90° counter-clockwise", Action::Rotate(-90.0))],
    );
    buttons(ui, &[("Mirror horizontally", Action::MirrorHorizontal), ("Mirror vertically", Action::MirrorVertical)]);
    buttons(ui, &[("Twice the size", Action::Stretch(2.0, 2.0)), ("Half the size", Action::Stretch(0.5, 0.5))]);
    if let Some(action) = picked {
        let [a, b, c, d] = apply(action, matrix, forward);
        // Each click is its own undo step, even on the same matrix
        let _ = crate::edit_commit::run_alone(app, "graph.node.param", json!({"id": node.0, "param": parameter, "value": {"t": "float4", "v": [a, b, c, d]}}));
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, apply, product};

    const IDENTITY: [f32; 4] = [1.0, 0.0, 0.0, 1.0];

    fn close(left: [f32; 4], right: [f32; 4]) -> bool {
        left.iter().zip(right).all(|(l, r)| (l - r).abs() < 1e-5)
    }

    #[test]
    fn actions_combine_with_the_current_matrix() {
        // Two quarter turns make a half turn, and a half turn twice is the identity again
        let quarter = apply(Action::Rotate(90.0), IDENTITY, false);
        assert!(close(apply(Action::Rotate(90.0), quarter, false), apply(Action::Rotate(180.0), IDENTITY, false)));
        assert!(close(apply(Action::Rotate(180.0), apply(Action::Rotate(180.0), IDENTITY, false), false), IDENTITY));

        // A mirror undoes itself; a stretch is undone by its inverse
        assert!(close(apply(Action::MirrorHorizontal, apply(Action::MirrorHorizontal, quarter, false), false), quarter));
        assert!(close(apply(Action::Stretch(0.5, 0.5), apply(Action::Stretch(2.0, 2.0), quarter, false), false), quarter));

        // Drawing twice as large shrinks the sampled area: the matrix entries halve
        let doubled = apply(Action::Stretch(2.0, 2.0), IDENTITY, false);
        assert!(doubled[0] < IDENTITY[0] && doubled[3] < IDENTITY[3]);
    }

    #[test]
    fn a_drawing_matrix_takes_the_inverse_of_each_action() {
        // Text draws through its matrix: twice the size grows the entries
        let doubled = apply(Action::Stretch(2.0, 2.0), IDENTITY, true);
        assert!(doubled[0] > IDENTITY[0] && doubled[3] > IDENTITY[3]);

        // The same actions on a drawing matrix and on a sampling matrix stay inverses of each other
        let actions = [Action::Rotate(90.0), Action::MirrorVertical, Action::Stretch(2.0, 0.5)];
        let (drawing, sampling) =
            actions.iter().fold((IDENTITY, IDENTITY), |(drawing, sampling), action| (apply(*action, drawing, true), apply(*action, sampling, false)));
        assert!(close(product(drawing, sampling), IDENTITY));
    }
}
