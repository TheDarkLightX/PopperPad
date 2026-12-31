//! Checks one object after each of many changes. `tools/rust_parity/damage.py` makes the same changes.

use popperpad_core::error::{Error, Result};
use popperpad_core::Json;

/// The first problem of the object after each list of changes, or null.
pub fn problems(object: &Json, damages: &Json, check: impl Fn(&Json) -> Result<()>) -> Json {
    let first_problem = |changes: &Json| match check(&changed(object, changes)) {
        Ok(()) => Json::Null,
        Err(Error { class, message }) => vec![class.to_owned(), message].into(),
    };
    Json::Array(items(damages).iter().map(first_problem).collect())
}

fn items(value: &Json) -> &[Json] {
    value.as_array().expect("an array")
}

/// Each change is `[path]`, which removes what is there, `[path, new]`, or `[path, part, times]` for a long text or
/// list. One past the end of a list appends.
pub fn changed(object: &Json, changes: &Json) -> Json {
    let mut object = object.clone();
    for change in items(changes) {
        match items(change) {
            [path] => remove(&mut object, items(path)),
            [path, new] => *place(&mut object, items(path)) = new.clone(),
            [path, part, times] => *place(&mut object, items(path)) = repeated(part, index(times)),
            _ => panic!("not a change"),
        }
    }
    object
}

fn remove(object: &mut Json, path: &[Json]) {
    let (last, way) = path.split_last().expect("a place inside the object");
    match (place(object, way), last) {
        (Json::Object(map), Json::Str(key)) => drop(map.shift_remove(key)),
        (Json::Array(list), step) => drop(list.remove(index(step))),
        _ => panic!("nothing to remove"),
    }
}

fn place<'a>(object: &'a mut Json, path: &[Json]) -> &'a mut Json {
    path.iter()
        .fold(object, |parent, step| match (parent, step) {
            (Json::Object(map), Json::Str(key)) => map.entry(key.clone()).or_insert(Json::Null),
            (Json::Array(list), step) => {
                let step = index(step);
                if step == list.len() {
                    list.push(Json::Null);
                }
                &mut list[step]
            }
            _ => panic!("no such place"),
        })
}

fn index(value: &Json) -> usize {
    let number = value.as_u64().expect("a whole number");
    usize::try_from(number).expect("a small number")
}

fn repeated(part: &Json, times: usize) -> Json {
    match part {
        Json::Str(text) => text.repeat(times).into(),
        Json::Array(items) => Json::Array(vec![items.as_slice(); times].concat()),
        _ => panic!("only a text or a list is repeated"),
    }
}
