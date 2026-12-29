use crate::types::{MathMarkup, MathResolver};
use std::cell::RefCell;
use crate::util::hash::HashMap;
use std::rc::Rc;

type Found = HashMap<(u64, String), Option<Rc<MathMarkup>>>;

struct Math {
    resolver: MathResolver,
    found: Found,
}

thread_local! {
    static MATH: RefCell<Option<Math>> = const { RefCell::new(None) };
}

struct Restore(Option<Math>);

impl Drop for Restore {
    fn drop(&mut self) {
        MATH.set(self.0.take());
    }
}

pub fn with_math<T>(math: Option<MathResolver>, run: impl FnOnce() -> T) -> T {
    let _restore = Restore(MATH.replace(math.map(|resolver| Math { resolver, found: HashMap::default() })));
    run()
}

/// Match Mermaid: diagram titles stay plain text.
pub fn without_math<T>(run: impl FnOnce() -> T) -> T {
    with_math(None, run)
}

pub fn math_active() -> bool {
    MATH.with_borrow(Option::is_some)
}

pub fn typeset(tex: &str, size: f64) -> Option<Rc<MathMarkup>> {
    let key = (size.to_bits(), tex.to_string());
    let (resolver, known) = MATH.with_borrow(|math| math.as_ref().map(|m| (m.resolver.clone(), m.found.get(&key).cloned())))?;
    if let Some(known) = known {
        return known;
    }
    let valid = |n: f64| n.is_finite() && n > 0.0;
    let markup = resolver(tex, size).filter(|m| valid(m.width) && valid(m.height)).map(Rc::new);
    MATH.with_borrow_mut(|math| math.as_mut().map(|m| m.found.insert(key, markup.clone())));
    markup
}
