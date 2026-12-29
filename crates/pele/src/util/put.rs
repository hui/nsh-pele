//! What the `text!` and `put!` macros write: each value straight to the end of a string.

use std::borrow::Cow;
use std::fmt::Write;

/// A value with a plain text form, the one `{}` gives.
pub trait Put {
    fn put_to(&self, out: &mut String);

    /// About how long that text is.
    #[inline]
    fn size(&self) -> usize {
        8
    }
}

pub trait PutInto {
    /// Makes room for this many bytes more, and for what is likely to follow them.
    fn make_room(&mut self, size: usize);
    fn put<T: Put + ?Sized>(&mut self, value: &T);
    fn put_formatted(&mut self, value: std::fmt::Arguments);
}

impl PutInto for String {
    #[inline]
    fn make_room(&mut self, size: usize) {
        if self.capacity() - self.len() < size {
            grow(self, size);
        }
    }

    #[inline]
    fn put<T: Put + ?Sized>(&mut self, value: &T) {
        value.put_to(self);
    }

    fn put_formatted(&mut self, value: std::fmt::Arguments) {
        _ = self.write_fmt(value);
    }
}

// A string that `put!` writes to twice is most often the content of a group, and gets long.
#[cold]
fn grow(text: &mut String, size: usize) {
    text.reserve(size.max(text.len() * 2).max(256));
}

impl<T: Put + ?Sized> Put for &T {
    #[inline]
    fn put_to(&self, out: &mut String) {
        (**self).put_to(out);
    }

    #[inline]
    fn size(&self) -> usize {
        (**self).size()
    }
}

impl<T: Put + ?Sized> Put for &mut T {
    #[inline]
    fn put_to(&self, out: &mut String) {
        (**self).put_to(out);
    }

    #[inline]
    fn size(&self) -> usize {
        (**self).size()
    }
}

impl Put for str {
    #[inline]
    fn put_to(&self, out: &mut String) {
        out.push_str(self);
    }

    #[inline]
    fn size(&self) -> usize {
        self.len()
    }
}

impl Put for String {
    #[inline]
    fn put_to(&self, out: &mut String) {
        out.push_str(self);
    }

    #[inline]
    fn size(&self) -> usize {
        self.len()
    }
}

impl Put for Cow<'_, str> {
    #[inline]
    fn put_to(&self, out: &mut String) {
        out.push_str(self);
    }

    #[inline]
    fn size(&self) -> usize {
        self.len()
    }
}

impl Put for char {
    #[inline]
    fn put_to(&self, out: &mut String) {
        out.push(*self);
    }
}

impl Put for u64 {
    fn put_to(&self, out: &mut String) {
        let mut digits = [0; 20];
        let mut start = digits.len();
        let mut n = *self;
        loop {
            start -= 1;
            digits[start] = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        out.extend(digits[start..].iter().map(|&digit| char::from(digit)));
    }
}

impl Put for i64 {
    fn put_to(&self, out: &mut String) {
        if *self < 0 {
            out.push('-');
        }
        self.unsigned_abs().put_to(out);
    }
}

macro_rules! whole {
    ($($small:ty as $wide:ty),*) => {$(
        impl Put for $small {
            #[inline]
            fn put_to(&self, out: &mut String) {
                (*self as $wide).put_to(out);
            }
        }
    )*};
}

whole!(u8 as u64, u32 as u64, usize as u64, i32 as i64, isize as i64);

impl Put for f64 {
    fn put_to(&self, out: &mut String) {
        if self.fract() == 0.0 && self.abs() < 1e15 && *self != 0.0 {
            (*self as i64).put_to(out);
        } else {
            _ = write!(out, "{self}");
        }
    }
}
