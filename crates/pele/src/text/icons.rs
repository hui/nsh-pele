use crate::types::IconResolver;
use std::cell::RefCell;
use crate::util::hash::HashMap;

struct Icons {
    resolver: IconResolver,
    found: HashMap<String, bool>,
}

thread_local! {
    // The host's icons for the render in progress. A label leaves room for an icon only when the
    // host has one by that name, and layout has to know that before anything is drawn.
    static ICONS: RefCell<Option<Icons>> = const { RefCell::new(None) };
}

pub fn with_icons<T>(icons: Option<IconResolver>, run: impl FnOnce() -> T) -> T {
    struct Restore(Option<Icons>);
    impl Drop for Restore {
        fn drop(&mut self) {
            ICONS.set(self.0.take());
        }
    }
    let _restore = Restore(ICONS.replace(icons.map(|resolver| Icons { resolver, found: HashMap::default() })));
    run()
}

/// Whether the host draws an icon by this name.
pub fn has_icon(name: &str) -> bool {
    let resolver = ICONS.with_borrow(|icons| icons.as_ref().map(|i| (i.resolver.clone(), i.found.get(name).copied())));
    match resolver {
        None => false,
        Some((_, Some(known))) => known,
        Some((resolver, None)) => {
            let known = resolver(name).is_some_and(|markup| !markup.is_empty());
            ICONS.with_borrow_mut(|icons| icons.as_mut().map(|i| i.found.insert(name.into(), known)));
            known
        }
    }
}
