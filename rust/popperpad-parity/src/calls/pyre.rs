use crate::arguments::texts;
use crate::{text, Answer};
use popperpad_core::pyre::{Pattern, Refused};
use popperpad_core::{object, Error, Json};

pub fn run(call: &str, arguments: &[Json]) -> Answer {
    assert_eq!(call, "search", "no such call: pyre.{call}");
    let texts: Vec<String> = texts(&arguments[1]);
    match Pattern::new(text(&arguments[0])) {
        Ok(pattern) => {
            let found = texts.iter().map(|text| pattern.is_in(text));
            Ok(found.collect::<Vec<_>>().into())
        }
        Err(Refused::Invalid(problem)) => Ok(object! {"refused" => problem}),
        Err(Refused::Raised(problem)) => Err(Error::value(problem)),
    }
}
