use std::rc::Rc;

use gpui::{Action, App, KeyBinding, KeyBindingContextPredicate};

/// Binds keys in a context. `secondary-` means cmd on macOS and ctrl elsewhere,
/// which [`KeyBinding::new`] does not accept.
pub(crate) fn bind<K: AsRef<str>>(
    context: &str,
    bindings: impl IntoIterator<Item = (K, Box<dyn Action>)>,
    cx: &mut App,
) {
    let predicate =
        Rc::new(KeyBindingContextPredicate::parse(context).expect("the context is a constant"));
    let bindings: Vec<_> = bindings
        .into_iter()
        .map(|(keys, action)| {
            KeyBinding::load(
                keys.as_ref(),
                action,
                Some(predicate.clone()),
                false,
                None,
                cx,
            )
            .expect("the keystrokes are constants")
        })
        .collect();
    cx.bind_keys(bindings);
}
