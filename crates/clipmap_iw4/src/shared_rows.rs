//! Immutable collision rows may borrow an external, read-only backing.
//! Region/atlas edits use copy-on-write, leaving the installed source intact.
use alloc::{sync::Arc, vec::Vec};
use core::{
    fmt,
    ops::{Deref, DerefMut},
};

#[derive(Clone)]
enum Backing<T> {
    Owned(Arc<Vec<T>>),
    Shared(Arc<dyn AsRef<[T]> + Send + Sync>),
}

#[derive(Clone)]
pub struct SharedRows<T: Clone>(Backing<T>);

impl<T: Clone> Default for SharedRows<T> {
    fn default() -> Self {
        Vec::new().into()
    }
}
impl<T: Clone> From<Vec<T>> for SharedRows<T> {
    fn from(rows: Vec<T>) -> Self {
        Self(Backing::Owned(Arc::new(rows)))
    }
}
impl<T: Clone> SharedRows<T> {
    pub fn from_shared(rows: impl AsRef<[T]> + Send + Sync + 'static) -> Self {
        Self(Backing::Shared(Arc::new(rows)))
    }
    pub fn as_slice(&self) -> &[T] {
        match &self.0 {
            Backing::Owned(rows) => rows.as_slice(),
            Backing::Shared(rows) => rows.as_ref().as_ref(),
        }
    }
    fn owned_mut(&mut self) -> &mut Vec<T> {
        if let Backing::Shared(rows) = &self.0 {
            self.0 = Backing::Owned(Arc::new(rows.as_ref().as_ref().to_vec()));
        }
        match &mut self.0 {
            Backing::Owned(rows) => Arc::make_mut(rows),
            Backing::Shared(_) => unreachable!(),
        }
    }
    pub fn push(&mut self, row: T) {
        self.owned_mut().push(row);
    }
    pub fn reserve(&mut self, n: usize) {
        self.owned_mut().reserve(n);
    }
    pub fn resize(&mut self, n: usize, row: T) {
        self.owned_mut().resize(n, row);
    }
    pub fn extend_from_slice(&mut self, rows: &[T]) {
        self.owned_mut().extend_from_slice(rows);
    }
    pub fn dedup(&mut self)
    where
        T: PartialEq,
    {
        self.owned_mut().dedup();
    }
}
impl<T: Clone> Deref for SharedRows<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}
impl<T: Clone> DerefMut for SharedRows<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.owned_mut().as_mut_slice()
    }
}
impl<T: Clone + fmt::Debug> fmt::Debug for SharedRows<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.as_slice().fmt(f)
    }
}
impl<T: Clone + PartialEq> PartialEq for SharedRows<T> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl<T: Clone> FromIterator<T> for SharedRows<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        iter.into_iter().collect::<Vec<_>>().into()
    }
}
impl<T: Clone> Extend<T> for SharedRows<T> {
    fn extend<I: IntoIterator<Item = T>>(&mut self, iter: I) {
        self.owned_mut().extend(iter);
    }
}
impl<'a, T: Clone> IntoIterator for &'a SharedRows<T> {
    type Item = &'a T;
    type IntoIter = core::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<'a, T: Clone> IntoIterator for &'a mut SharedRows<T> {
    type Item = &'a mut T;
    type IntoIter = core::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}
