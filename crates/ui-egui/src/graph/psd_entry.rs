use super::psd_layer::PsdLayer;

/// An entry of the layer list, top first: a layer, or a folder of layers.
#[derive(Clone)]
pub(super) enum PsdEntry {
    Layer(PsdLayer),
    Group { name: String, layers: Vec<PsdLayer> },
}
