#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RenderError {
    Timeout,
    Unsupported,
}
