//! Labelled controls for the function nodes whose stored value is an encoded setting: a swizzle's source components,
//! a sampler's image index and mode, and a while loop's iteration limit. The stored values stay as they were, so
//! a graph saves and reloads the same.

use craft_behavior::value::EditEvents;
use craft_ui::contract::{Bind, Entry, Props as _, Show as _, ShowContainer as _, Sizing};
use craft_ui::form::{Field, FieldDecimals, SliderField, SliderFieldLayout};
use craft_ui::pickers::Select;
use craft_ui::text::NumberField;
use egui::Ui;
use materialcraft_engine::core::Value;

use crate::i18n::tr;
use crate::value_editor::with_component;

/// The captions of the components of a swizzle's result and of the source components it can read, in index order.
static AXES: [&str; 4] = ["X", "Y", "Z", "W"];
/// The slider's track for a while loop's limit; a typed value may reach past it.
const LOOP_LIMIT_TRACK: std::ops::RangeInclusive<f64> = 0.0..=256.0;

/// What a function node's setting is, by the node's operation id.
enum Setting {
    Swizzle,
    Sampler,
    LoopLimit,
}

fn setting(op: &str) -> Option<Setting> {
    match op {
        "swizzle1" | "swizzle2" | "swizzle3" | "swizzle4" | "iswizzle1" | "iswizzle2" | "iswizzle3" | "iswizzle4" => Some(Setting::Swizzle),
        "samplecol" | "samplelum" => Some(Setting::Sampler),
        "while" => Some(Setting::LoopLimit),
        _ => None,
    }
}

/// Whether the operation `op` has labelled controls here instead of the raw value fields.
pub(crate) fn handles(op: &str) -> bool {
    setting(op).is_some()
}

/// A sampler's mode as the filtering and addressing it stands for: bit 0 filters bilinearly, bit 1 clamps at the edge.
/// Mode 0, the default, is nearest filtering with repeat.
pub(crate) fn sample_mode_parts(mode: i32) -> (bool, bool) {
    (mode & 1 != 0, mode & 2 != 0)
}

/// The sampler's mode for bilinear or nearest filtering and clamped or repeated addressing.
pub(crate) fn sample_mode(bilinear: bool, clamp: bool) -> i32 {
    i32::from(bilinear) | (i32::from(clamp) << 1)
}

/// `value`, a sampler's `[image input, mode]`, with the mode replaced and the image input kept.
pub(crate) fn with_sample_mode(value: &Value, mode: i32) -> Value {
    crate::value_editor::with_component(value, 1, f64::from(mode))
}

/// Draw the controls for node operation `op` holding `value`; `None` when the operation has no labelled controls.
pub(crate) fn show(ui: &mut Ui, op: &str, value: &Value) -> Option<EditEvents<Value>> {
    Some(match (setting(op)?, value) {
        (Setting::Swizzle, _) => swizzle(ui, value),
        (Setting::Sampler, Value::Int2([image, mode])) => sampler(ui, value, *image, *mode),
        (Setting::LoopLimit, Value::Int(limit)) => loop_limit(ui, *limit),
        _ => return None,
    })
}

/// One source component per result component. The source's width is not known to the panel, so all four are offered.
fn swizzle(ui: &mut Ui, value: &Value) -> EditEvents<Value> {
    let sources: Vec<Entry<i32>> = AXES.iter().zip(0..).map(|(axis, index)| Entry::new(index, tr(axis))).collect();
    let current: Vec<i32> = match value {
        Value::Int(a) => vec![*a],
        Value::Int2(v) => v.to_vec(),
        Value::Int3(v) => v.to_vec(),
        Value::Int4(v) => v.to_vec(),
        _ => Vec::new(),
    };
    let mut events = EditEvents::new();
    for (index, (source, axis)) in current.into_iter().zip(AXES).enumerate() {
        let picked = Field::new(tr(axis))
            .show(ui, |ui, _| Select::new(tr(axis), Bind::given(source), &sources).sizing(Sizing::FillWidth).show(ui).events)
            .inner
            .unwrap_or_default();
        events.extend(picked.map(|source| with_component(value, index, f64::from(source))));
    }
    events
}

/// The image input's index, the filtering and the addressing of a sampler.
fn sampler(ui: &mut Ui, value: &Value, image: i32, mode: i32) -> EditEvents<Value> {
    let (bilinear, clamp) = sample_mode_parts(mode);
    let filtering = [Entry::new(false, tr("Nearest")), Entry::new(true, tr("Bilinear"))];
    let addressing = [Entry::new(false, tr("Repeat")), Entry::new(true, tr("Clamp"))];
    let mut events = EditEvents::new();

    let number = f64::from(image);
    let picked = Field::new(tr("Image input"))
        .show(ui, |ui, _| {
            NumberField::new(tr("Image input"), Bind::given(Some(number)))
                .sizing(Sizing::FillWidth)
                .scrub_step(0.1)
                .fixed_decimals(0)
                .commit_decimals(0)
                .range(0.0..=f64::from(i32::MAX))
                .show(ui)
                .edit
                .events
        })
        .inner
        .unwrap_or_default();
    events.extend(picked.map(|typed| with_component(value, 0, typed.unwrap_or(number))));

    let picked = Field::new(tr("Filtering"))
        .show(ui, |ui, _| Select::new(tr("Filtering"), Bind::given(bilinear), &filtering).sizing(Sizing::FillWidth).show(ui).events)
        .inner
        .unwrap_or_default();
    events.extend(picked.map(|bilinear| with_sample_mode(value, sample_mode(bilinear, clamp))));

    let picked = Field::new(tr("Addressing"))
        .show(ui, |ui, _| Select::new(tr("Addressing"), Bind::given(clamp), &addressing).sizing(Sizing::FillWidth).show(ui).events)
        .inner
        .unwrap_or_default();
    events.extend(picked.map(|clamp| with_sample_mode(value, sample_mode(bilinear, clamp))));
    events
}

/// A while loop's maximum iteration count.
fn loop_limit(ui: &mut Ui, limit: i32) -> EditEvents<Value> {
    SliderField::new(tr("Maximum iterations"), Bind::given(f64::from(limit)), LOOP_LIMIT_TRACK)
        .layout(SliderFieldLayout::Inline)
        .step(1.0)
        .field_decimals(FieldDecimals::Step)
        .typed_range(0.0..=f64::from(i32::MAX))
        .show(ui)
        .edit
        .events
        .map(|shown| Value::Int(shown.round() as i32))
}

#[cfg(test)]
mod tests {
    use super::{sample_mode, sample_mode_parts, with_sample_mode};
    use crate::value_editor::with_component;
    use materialcraft_engine::core::Value;

    /// Guards the sampler's stored mode (the engine reads the same encoding): every filtering and addressing pair
    /// survives a round trip, no two pairs share a mode, and the default mode 0 stays nearest with repeat.
    #[test]
    fn a_sampler_mode_round_trips_its_filtering_and_addressing() {
        let pairs = [(false, false), (true, false), (false, true), (true, true)];
        let modes: Vec<i32> = pairs.iter().map(|&(bilinear, clamp)| sample_mode(bilinear, clamp)).collect();
        for (pair, mode) in pairs.iter().zip(&modes) {
            assert_eq!(sample_mode_parts(*mode), *pair);
        }
        let mut distinct = modes.clone();
        distinct.sort_unstable();
        distinct.dedup();
        assert_eq!(distinct.len(), pairs.len(), "modes {modes:?}");
        assert_eq!(sample_mode_parts(0), (false, false), "an untouched sampler stays nearest with repeat");
    }

    /// Changing a sampler's mode keeps its image input and the other way round; a swizzle edit moves one component.
    #[test]
    fn an_edit_changes_only_its_own_component() {
        let sampler = Value::Int2([3, 0]);
        let changed = with_sample_mode(&sampler, sample_mode(true, true));
        let Value::Int2([image, mode]) = changed else { panic!("still an Int2: {changed:?}") };
        assert_eq!(image, 3);
        assert_ne!(mode, 0);

        let swizzle = Value::Int4([0, 1, 2, 3]);
        assert_eq!(with_component(&swizzle, 2, 0.0), Value::Int4([0, 1, 0, 3]));
    }
}
