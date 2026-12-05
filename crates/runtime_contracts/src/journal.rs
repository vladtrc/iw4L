//! A host-aged stream with independent consumer positions.
use std::collections::VecDeque;

#[derive(Clone, Debug, Default)]
pub struct JournalCursor {
    next: u64,
}

#[derive(Debug)]
pub struct EventJournal<T> {
    entries: VecDeque<T>,
    first: u64,
    boundary: u64,
}

impl<T> Default for EventJournal<T> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            first: 0,
            boundary: 0,
        }
    }
}

impl<T> EventJournal<T> {
    pub fn write(&mut self, event: T) {
        self.entries.push_back(event);
    }

    pub fn write_batch(&mut self, events: impl IntoIterator<Item = T>) {
        self.entries.extend(events);
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.first = self.first.saturating_add(self.entries.len() as u64);
        self.boundary = self.first;
        self.entries.clear();
    }

    pub fn advance(&mut self) {
        let expired = (self.boundary - self.first) as usize;
        self.entries.drain(..expired);
        self.first = self.boundary;
        self.boundary = self.first + self.entries.len() as u64;
    }

    pub fn read<'a>(&'a self, cursor: &'a mut JournalCursor) -> impl Iterator<Item = &'a T> + 'a {
        cursor.next = cursor.next.max(self.first);
        let offset = (cursor.next - self.first) as usize;
        self.entries
            .iter()
            .skip(offset)
            .inspect(move |_| cursor.next += 1)
    }

    pub fn drain_all(&mut self) -> impl Iterator<Item = T> + '_ {
        self.first = self.first.saturating_add(self.entries.len() as u64);
        self.boundary = self.first;
        self.entries.drain(..)
    }
}
