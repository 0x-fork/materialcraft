/// One register's runtime uniform input and magnitude calculation.
#[derive(Clone, Copy)]
pub(super) enum Step {
    Position,
    Resident(usize),
    Uniform,
    Sample { image: usize, dimensions: bool },
    Forward,
    Maximum(usize, usize),
    Arithmetic { multiply: bool },
    Boolean,
}
