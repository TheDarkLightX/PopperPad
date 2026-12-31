use crate::arguments::{flag, integer};
use crate::Answer;
use popperpad::rich::{Look, Screen};
use popperpad::tui::object_tree;
use popperpad_core::Json;

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    assert_eq!(call, "object", "no such call: tui.{call}");
    let width = integer(&arguments[1]).try_into();
    let screen = Screen {
        width: width.expect("a small number"),
        look: if flag(&arguments[2]) {
            Look::Colored
        } else {
            Look::Plain
        },
    };
    let mut shown = String::new();
    object_tree(&arguments[0]).print(&mut shown, screen);
    Ok(shown.into())
}
