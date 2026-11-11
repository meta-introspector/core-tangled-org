#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    Warming,
    Ready,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved<T> {
    Warming,
    Ready(T),
}

impl<T> Resolved<T> {
    pub fn is_warming(&self) -> bool {
        matches!(self, Resolved::Warming)
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Resolved<U> {
        match self {
            Resolved::Ready(value) => Resolved::Ready(f(value)),
            Resolved::Warming => Resolved::Warming,
        }
    }

    pub fn ready_or_default(self) -> T
    where
        T: Default,
    {
        match self {
            Resolved::Ready(value) => value,
            Resolved::Warming => T::default(),
        }
    }
}
