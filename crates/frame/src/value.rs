#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameValue<T: Send + Sync + 'static> {
    pub value: T,
}

impl<T: Send + Sync + 'static> FrameValue<T> {
    pub fn wrap(value: T) -> Self {
        Self { value }
    }
}
impl<T: Send + Sync + 'static> std::ops::Deref for FrameValue<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
impl<T: Send + Sync + 'static> std::ops::DerefMut for FrameValue<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameMessage<T: Send + Sync + 'static> {
    pub value: T,
}

impl<T: Send + Sync + 'static> FrameMessage<T> {
    pub fn wrap(value: T) -> Self {
        Self { value }
    }
}
impl<T: Send + Sync + 'static> std::ops::Deref for FrameMessage<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

/// Plain-Rust change-tracked value with an explicit monotonic revision counter.
#[derive(Clone, Debug)]
pub struct Tracked<T> {
    value: T,
    rev: u64,
}

impl<T: Default> Default for Tracked<T> {
    fn default() -> Self {
        Self {
            value: T::default(),
            rev: 1,
        }
    }
}

impl<T> Tracked<T> {
    pub fn new(value: T) -> Self {
        Self { value, rev: 1 }
    }

    pub fn rev(&self) -> u64 {
        self.rev
    }

    pub fn get(&self) -> &T {
        &self.value
    }

    pub fn get_mut(&mut self) -> &mut T {
        self.rev = self.rev.wrapping_add(1);
        &mut self.value
    }

    pub fn set(&mut self, value: T) {
        self.value = value;
        self.rev = self.rev.wrapping_add(1);
    }

    pub fn touch(&mut self) {
        self.rev = self.rev.wrapping_add(1);
    }
}

impl<T> std::ops::Deref for Tracked<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}
