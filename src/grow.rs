//! A list that can grow while others look at what is in it.
use std::cell::{Cell, OnceCell};
use std::ops::{Deref, Index};

/// Nothing in here ever moves or goes away: each chunk is twice as long as the one before.
pub struct Grow<T> {
    chunks: [OnceCell<Box<[OnceCell<T>]>>; 28],
    len: Cell<usize>,
}

const FIRST: usize = 16;

/// The chunk that `i` is in, and where.
fn place(i: usize) -> (usize, usize) {
    let k = (i / FIRST + 1).ilog2() as usize;
    (k, i - FIRST * ((1 << k) - 1))
}

impl<T> Default for Grow<T> {
    fn default() -> Self {
        Grow { chunks: [const { OnceCell::new() }; 28], len: Cell::new(0) }
    }
}
impl<T> Grow<T> {
    /// Returns where it is.
    pub fn push(&self, x: T) -> usize {
        let i = self.len.get();
        let (k, at) = place(i);
        let chunk = self.chunks[k].get_or_init(|| (0..FIRST << k).map(|_| OnceCell::new()).collect());
        assert!(chunk[at].set(x).is_ok(), "this place is free");
        self.len.set(i + 1);
        i
    }
    pub fn len(&self) -> usize {
        self.len.get()
    }
    /// What is there now, and what is added until this ends.
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        let mut i = 0;
        std::iter::from_fn(move || {
            i += 1;
            (i <= self.len()).then(|| &self[i - 1])
        })
    }
}
impl<T> Index<usize> for Grow<T> {
    type Output = T;
    fn index(&self, i: usize) -> &T {
        let (k, at) = place(i);
        self.chunks[k].get().and_then(|c| c[at].get()).expect("an item that is there")
    }
}

/// A list that is filled in once, some time after it is made. Until then it is empty.
pub struct Later<T>(OnceCell<Vec<T>>);

impl<T> Default for Later<T> {
    fn default() -> Self {
        Later(OnceCell::new())
    }
}
impl<T> Later<T> {
    pub fn set(&self, v: Vec<T>) {
        assert!(self.0.set(v).is_ok(), "this is filled in once");
    }
}
impl<'a, T> IntoIterator for &'a Later<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
impl<T> Deref for Later<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        self.0.get().map_or(&[], |v| v)
    }
}

/// Something that was read from a file, or that the compiler made out of that.
pub enum Of<'a, T> {
    Read(&'a T),
    Made(Box<T>),
}
impl<T> Deref for Of<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        match self {
            Of::Read(x) => x,
            Of::Made(x) => x,
        }
    }
}
